//! A subscription carries only invalidation hints. Graph contents always go
//! through the existing project-bound read capability, including after rename.
use super::*;
use async_channel::{Receiver, Sender};
use notify::{
    Config, Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher,
    event::{AccessKind, AccessMode},
};

/// Drop the receiver when the last visible relationship view goes away.
/// Unsupported filesystems can still use explicit refresh.
pub fn watch_story(runtime: &crate::Runtime) -> Receiver<()> {
    let (tx, rx) = async_channel::bounded(1);
    if !runtime.engine().is_ssh_project() {
        let root = runtime.engine().cwd().to_owned();
        runtime.engine().spawn(subscribe(root, tx));
    }
    rx
}

async fn subscribe(root: PathBuf, changed: Sender<()>) {
    loop {
        if changed.is_closed() {
            return;
        }
        let (rearm, directory) = async_channel::bounded(1);
        let path = root.clone();
        let signal = changed.clone();
        let Ok(Ok(watcher)) =
            tokio::task::spawn_blocking(move || install(&path, signal, rearm)).await
        else {
            return;
        };
        // Cover writes between the initial snapshot and watch installation.
        let _ = changed.try_send(());
        let restart = tokio::select! {
            _ = changed.closed() => false,
            result = directory.recv() => result.is_ok(),
        };
        let _ = tokio::task::spawn_blocking(move || drop(watcher)).await;
        if !restart {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
}

fn install(root: &Path, changed: Sender<()>, rearm: Sender<()>) -> Result<RecommendedWatcher> {
    let files = EditorFiles::open(root)?;
    let story = files.root().join("story");
    let parent = story.clone();
    let notes = story.join("notes.json");
    let mut watcher = RecommendedWatcher::new(
        move |result: notify::Result<Event>| {
            let Ok(event) = result else {
                let _ = rearm.try_send(());
                return;
            };
            if event.need_rescan() {
                let _ = rearm.try_send(());
                return;
            }
            if !matches!(
                event.kind,
                EventKind::Create(_)
                    | EventKind::Modify(_)
                    | EventKind::Remove(_)
                    | EventKind::Access(AccessKind::Close(AccessMode::Write))
            ) {
                return;
            }
            if event.paths.contains(&parent) {
                let _ = rearm.try_send(());
            } else if event.paths.contains(&notes) {
                let _ = changed.try_send(());
            }
        },
        Config::default().with_follow_symlinks(false),
    )?;
    // Watch the parent first so replacing the entire story directory (as
    // during a restore) cannot strand us watching an obsolete inode.
    watcher.watch(files.root(), RecursiveMode::NonRecursive)?;
    if std::fs::symlink_metadata(&story).is_ok_and(|meta| meta.is_dir()) {
        watcher.watch(&story, RecursiveMode::NonRecursive)?;
    }
    Ok(watcher)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, time::Duration};

    async fn notification(rx: &Receiver<()>) {
        tokio::time::timeout(Duration::from_secs(10), rx.recv())
            .await
            .expect("watcher timed out")
            .expect("watcher closed");
    }

    #[tokio::test]
    async fn subscription_follows_story_directory_replacements_and_stops() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().to_owned();
        let (tx, rx) = async_channel::bounded(1);
        let task = tokio::spawn(subscribe(root.clone(), tx));
        notification(&rx).await;
        let story = root.join("story");
        fs::create_dir(&story).unwrap();
        // Directory creation rearms the subscription. Its initial notification
        // is emitted after the replacement watch has been installed.
        notification(&rx).await;
        fs::write(story.join("temporary"), "first").unwrap();
        fs::rename(story.join("temporary"), story.join("notes.json")).unwrap();
        notification(&rx).await;
        assert_eq!(
            fs::read_to_string(story.join("notes.json")).unwrap(),
            "first"
        );

        // Drain notifications already queued for the preceding operation.
        while rx.try_recv().is_ok() {}
        fs::remove_file(story.join("notes.json")).unwrap();
        notification(&rx).await;
        assert!(!story.join("notes.json").exists());

        fs::rename(&story, root.join("old-story")).unwrap();
        fs::create_dir(&story).unwrap();
        fs::write(story.join("notes.json"), "restored").unwrap();
        notification(&rx).await;
        assert_eq!(
            fs::read_to_string(story.join("notes.json")).unwrap(),
            "restored"
        );
        // Wait until rename/rearm notifications have settled. Then a fresh
        // write must be observed on the replacement directory.
        tokio::time::timeout(Duration::from_secs(10), async {
            while tokio::time::timeout(Duration::from_millis(300), rx.recv())
                .await
                .is_ok()
            {}
        })
        .await
        .expect("watcher did not settle");
        fs::write(story.join("notes.json"), "updated").unwrap();
        notification(&rx).await;
        assert_eq!(
            fs::read_to_string(story.join("notes.json")).unwrap(),
            "updated"
        );
        drop(rx);
        tokio::time::timeout(Duration::from_secs(10), task)
            .await
            .expect("watcher did not stop")
            .unwrap();
    }
}
