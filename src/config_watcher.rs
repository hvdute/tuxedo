use std::path::PathBuf;
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};

const DEBOUNCE: Duration = Duration::from_millis(200);

/// Spawn a background filesystem watcher on the parent directory of
/// `config_path`. Returns a receiver that produces a `()` notification each
/// time `config.toml` has been modified, created, or renamed (atomic save).
/// Events are debounced so burst saves trigger only one reload signal.
///
/// When `config_path` is a symlink (dotfiles deployment), the resolved
/// target's directory is watched too: edits land on the target inode in
/// that directory, and watching only the link's directory misses them
/// (verified on macOS/FSEvents for both target-path and through-link
/// writes).
///
/// When no watched directory can be watched (e.g. missing parent,
/// platform limit) the function returns `None` and the caller should
/// silently skip hot-reload support rather than crashing or flashing
/// an error.
pub fn spawn(config_path: PathBuf) -> Option<mpsc::Receiver<()>> {
    let resolved = crate::todo::resolve_symlink(&config_path);

    let mut targets: Vec<String> = Vec::new();
    let mut dirs: Vec<PathBuf> = Vec::new();
    for path in [&config_path, &resolved] {
        if let Some(name) = path.file_name().and_then(|n| n.to_str())
            && !targets.iter().any(|t| t == name)
        {
            targets.push(name.to_string());
        }
        if let Some(dir) = path.parent().map(|p| p.to_path_buf())
            && !dirs.contains(&dir)
        {
            dirs.push(dir);
        }
    }
    if targets.is_empty() || dirs.is_empty() {
        return None;
    }

    let (tx, rx) = mpsc::channel();
    let (evt_tx, evt_rx) = mpsc::channel();

    let mut watcher = RecommendedWatcher::new(
        move |res: notify::Result<Event>| {
            if let Ok(event) = res {
                let _ = evt_tx.send(event);
            }
        },
        notify::Config::default(),
    )
    .ok()?;

    // Best-effort per directory: a dangling symlink's target dir may
    // not exist yet, but the link dir alone still catches replacement.
    let mut watched_any = false;
    for dir in &dirs {
        if watcher.watch(dir, RecursiveMode::NonRecursive).is_ok() {
            watched_any = true;
        }
    }
    if !watched_any {
        return None;
    }

    thread::spawn(move || {
        let _watcher = watcher;
        let mut pending: Option<Instant> = None;

        loop {
            match evt_rx.recv_timeout(DEBOUNCE) {
                Ok(event) => {
                    if is_relevant(&event, &targets) {
                        pending = Some(Instant::now());
                    }
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }

            if let Some(since) = pending
                && since.elapsed() >= DEBOUNCE
            {
                if tx.send(()).is_err() {
                    break;
                }
                pending = None;
            }
        }
    });

    Some(rx)
}

fn is_relevant(event: &Event, targets: &[String]) -> bool {
    let matches_file = event.paths.iter().any(|p| {
        p.file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|name| targets.iter().any(|t| t == name))
    });

    if !matches_file {
        return false;
    }

    matches!(
        event.kind,
        EventKind::Create(_) | EventKind::Modify(_) | EventKind::Remove(_)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn watcher_delivers_changes() {
        let dir = std::env::temp_dir().join(format!(
            "tuxedo-config-watcher-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp dir");
        let path = dir.join("config.toml");
        std::fs::write(&path, "theme = Muted Slate\n").expect("write config");
        let rx = spawn(path.clone()).expect("start watcher");
        std::fs::write(path, "theme = Terminal\n").expect("update config");
        assert_eq!(rx.recv_timeout(Duration::from_secs(2)), Ok(()));
        drop(rx);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Editing the symlink *target* via its real path (the dotfiles
    /// checkout case) must still deliver, as must writing through the
    /// link itself. Watching only the link's directory misses both on
    /// macOS/FSEvents.
    #[cfg(unix)]
    #[test]
    fn watcher_delivers_changes_when_symlink_target_edited() {
        let base = std::env::temp_dir().join(format!(
            "tuxedo-config-watcher-link-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&base);
        let real_dir = base.join("real");
        let link_dir = base.join("linkdir");
        std::fs::create_dir_all(&real_dir).expect("create real dir");
        std::fs::create_dir_all(&link_dir).expect("create link dir");
        let target = real_dir.join("config.toml");
        std::fs::write(&target, "theme = Muted Slate\n").expect("write target");
        let link = link_dir.join("config.toml");
        std::os::unix::fs::symlink(&target, &link).expect("create symlink");

        let rx = spawn(link.clone()).expect("start watcher");
        // Edit through the real path, as a dotfiles checkout would.
        std::fs::write(&target, "theme = Terminal\n").expect("update target");
        assert_eq!(
            rx.recv_timeout(Duration::from_secs(2)),
            Ok(()),
            "edit via symlink target must notify"
        );
        // Edit through the link path itself.
        std::fs::write(&link, "theme = Dawn\n").expect("update through link");
        assert_eq!(
            rx.recv_timeout(Duration::from_secs(2)),
            Ok(()),
            "edit through symlink must notify"
        );
        drop(rx);
        let _ = std::fs::remove_dir_all(&base);
    }
}
