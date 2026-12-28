//! Follows a directory through a running Watchman.

use notify_fuzz::follow::Tree;
use serde::Deserialize;
use std::{path::Path, time::Duration};
use tokio::time::timeout;
use watchman_client::prelude::*;

query_result_type! {
    pub struct File {
        pub name: NameField,
        pub exists: ExistsField,
        pub kind: FileTypeField,
    }
}

pub struct Watched {
    pub client: Client,
    pub root: ResolvedRoot,
    subscription: watchman_client::Subscription<File>,
}

/// One message from Watchman.
pub enum Message {
    Files(Vec<File>),
    /// Everything that exists, as Watchman lost track or has just started.
    Fresh(Vec<File>),
    Other,
}

impl Watched {
    /// Starts watching, and only reports changes from now on.
    pub async fn new(root: &Path) -> Self {
        let client = Connector::new()
            .connect()
            .await
            .expect("is Watchman running?");
        let path = CanonicalPath::canonicalize(root).unwrap();
        let root = client.resolve_root(path).await.unwrap();
        // This waits until Watchman has seen everything that has happened.
        let clock = client.clock(&root, SyncTimeout::Default).await.unwrap();
        let (subscription, _) = client
            .subscribe::<File>(
                &root,
                SubscribeRequest {
                    since: Some(Clock::Spec(clock)),
                    empty_on_fresh_instance: false,
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        Self {
            client,
            root,
            subscription,
        }
    }

    pub async fn next(&mut self) -> Message {
        match self.subscription.next().await.unwrap() {
            watchman_client::SubscriptionData::FilesChanged(result) => {
                let files = result.files.unwrap_or_default();
                if result.is_fresh_instance {
                    Message::Fresh(files)
                } else {
                    Message::Files(files)
                }
            }
            _ => Message::Other,
        }
    }

    pub async fn next_within(&mut self, limit: Duration) -> Option<Message> {
        timeout(limit, self.next()).await.ok()
    }
}

/// Believes Watchman, without looking at the disk. Returns how many files it named.
pub fn follow(root: &Path, tree: &mut Tree, message: Message) -> usize {
    let files = match message {
        Message::Fresh(files) => {
            tree.clear();
            files
        }
        Message::Files(files) => files,
        Message::Other => vec![],
    };
    for file in &files {
        let path = root.join(&*file.name);
        if *file.exists {
            tree.insert(path);
        } else {
            tree.remove(&path);
        }
    }
    files.len()
}
