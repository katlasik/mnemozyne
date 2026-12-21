//! Where dev-bar reports are saved: a folder on the developer's machine (INBOX_DIR), read by
//! `.claude/hooks/inbox.sh`. Local development only; deployed environments have no inbox and no `/api/reports`.

use std::path::PathBuf;

use anyhow::Context;

pub struct DirInbox {
    dir: PathBuf,
}

impl DirInbox {
    pub fn new(dir: PathBuf) -> Self {
        Self { dir }
    }
}

impl DirInbox {
    /// Stores one file of a report; `name` has no folders. Returns where it went, for the log.
    pub async fn save(&self, name: &str, bytes: Vec<u8>) -> anyhow::Result<String> {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn dir_inbox_creates_the_folder_and_writes_the_file() {
        let dir = std::env::temp_dir().join(format!("mnemozyne-inbox-test-{}", std::process::id()));
        let inbox = DirInbox::new(dir.join("inbox"));
        let saved = inbox.save("r.json", b"{}".to_vec()).await.unwrap();
        assert_eq!(std::fs::read(&saved).unwrap(), b"{}");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
