/**
 * Release-test command for tuxedo.
 *
 * `/release-test` builds the release binary from this repository and links it
 * to `~/.local/bin/tuxedo-test` so the work-in-progress build can be launched
 * without replacing an installed `tuxedo`.
 *
 * Pass a directory to put the link somewhere else:
 *
 *   /release-test /tmp/bin
 */

import { access, lstat, mkdir, realpath, rm, symlink } from "node:fs/promises";
import { constants } from "node:fs";
import { homedir } from "node:os";
import { dirname, join, relative, resolve } from "node:path";

import type { ExtensionAPI } from "@earendil-works/pi-coding-agent";

const COMMAND = "release-test";
const LINK_NAME = "tuxedo-test";

async function repositoryRoot(pi: ExtensionAPI, cwd: string): Promise<string> {
	const result = await pi.exec("git", ["rev-parse", "--show-toplevel"], { cwd });
	if (result.code === 0 && result.stdout.trim()) {
		return result.stdout.trim();
	}
	return cwd;
}

async function replaceWithSymlink(linkPath: string, target: string): Promise<void> {
	await mkdir(dirname(linkPath), { recursive: true });

	try {
		const stats = await lstat(linkPath);
		if (stats.isDirectory() && !stats.isSymbolicLink()) {
			throw new Error(`${linkPath} is a directory`);
		}
		await rm(linkPath);
	} catch (error) {
		if ((error as NodeJS.ErrnoException).code !== "ENOENT") {
			throw error;
		}
	}

	// Resolve both sides first: a link under a symlinked directory (macOS
	// `/tmp` -> `/private/tmp`) would otherwise get a target relative to the
	// wrong physical path. A relative target also keeps the link valid if the
	// repository moves.
	const physicalLinkDir = await realpath(dirname(linkPath));
	const physicalTarget = await realpath(target);
	await symlink(relative(physicalLinkDir, physicalTarget), linkPath, "file");
}

function failureDetail(stdout: string, stderr: string): string {
	const output = [stderr.trim(), stdout.trim()].filter(Boolean).join("\n");
	if (!output) return "no output";
	return output.split("\n").slice(-12).join("\n");
}

export default function (pi: ExtensionAPI) {
	pi.registerCommand(COMMAND, {
		description: "Build the release binary and link it to ~/.local/bin/tuxedo-test",
		handler: async (args, ctx) => {
			const root = await repositoryRoot(pi, ctx.cwd);
			const binary = join(root, "target", "release", "tuxedo");
			const linkDir = args.trim() ? resolve(ctx.cwd, args.trim()) : join(homedir(), ".local", "bin");
			const linkPath = join(linkDir, LINK_NAME);

			ctx.ui.notify(`release-test: building ${root}`, "info");
			const build = await pi.exec("cargo", ["build", "--release", "--locked"], {
				cwd: root,
				timeout: 15 * 60 * 1000,
			});
			if (build.code !== 0) {
				ctx.ui.notify(
					`release-test: cargo build failed (exit ${build.code})\n${failureDetail(build.stdout, build.stderr)}`,
					"error",
				);
				return;
			}

			try {
				await access(binary, constants.X_OK);
				await replaceWithSymlink(linkPath, binary);
			} catch (error) {
				ctx.ui.notify(`release-test: ${(error as Error).message}`, "error");
				return;
			}

			ctx.ui.notify(`release-test: ${linkPath} -> ${binary}`, "info");
		},
	});
}
