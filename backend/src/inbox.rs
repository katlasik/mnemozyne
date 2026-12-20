//! Where dev-bar reports are saved: a local folder, or an S3 bucket on ECS, where tasks have no lasting disk.

use std::path::PathBuf;

use anyhow::Context;
use async_trait::async_trait;
#[cfg(feature = "aws")]
use aws_sdk_s3::{primitives::ByteStream, Client};

#[async_trait]
pub trait Inbox: Send + Sync {
    /// Stores one file of a report; `name` has no folders. Returns where it went, for the log.
    async fn save(&self, name: &str, content_type: &str, bytes: Vec<u8>) -> anyhow::Result<String>;
}

/// A folder on this machine (INBOX_DIR), read by `.claude/hooks/inbox.sh`.
pub struct DirInbox {
    dir: PathBuf,
}

impl DirInbox {
    pub fn new(dir: PathBuf) -> Self {
        Self { dir }
    }
}

#[async_trait]
impl Inbox for DirInbox {
    async fn save(&self, name: &str, _content_type: &str, bytes: Vec<u8>) -> anyhow::Result<String> {
        let dir = self.dir.clone();
        let path = dir.join(name);
        tokio::task::spawn_blocking(move || -> anyhow::Result<String> {
            std::fs::create_dir_all(&dir).with_context(|| format!("cannot create {}", dir.display()))?;
            std::fs::write(&path, bytes).with_context(|| format!("cannot write {}", path.display()))?;
            Ok(path.display().to_string())
        })
        .await
        .context("the file write did not finish")?
    }
}

/// An S3 bucket (INBOX_BUCKET); the app's role may only `PutObject` in it.
#[cfg(feature = "aws")]
pub struct S3Inbox {
    client: Client,
    bucket: String,
}

#[cfg(feature = "aws")]
impl S3Inbox {
    /// Connects with the default AWS credentials.
    pub async fn connect(bucket: String) -> Self {
        let sdk = aws_config::load_from_env().await;
        Self { client: Client::new(&sdk), bucket }
    }
}

#[cfg(feature = "aws")]
#[async_trait]
impl Inbox for S3Inbox {
    async fn save(&self, name: &str, content_type: &str, bytes: Vec<u8>) -> anyhow::Result<String> {
        let url = format!("s3://{}/{name}", self.bucket);
        self.client
            .put_object()
            .bucket(&self.bucket)
            .key(name)
            .content_type(content_type)
            .body(ByteStream::from(bytes))
            .send()
            .await
            .with_context(|| format!("cannot write {url}"))?;
        Ok(url)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn dir_inbox_creates_the_folder_and_writes_the_file() {
        let dir = std::env::temp_dir().join(format!("mnemozyne-inbox-test-{}", std::process::id()));
        let inbox = DirInbox::new(dir.join("inbox"));
        let saved = inbox.save("r.json", "application/json", b"{}".to_vec()).await.unwrap();
        assert_eq!(std::fs::read(&saved).unwrap(), b"{}");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
