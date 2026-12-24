//! Single writer guaranteed by capture.lock. Retry bytes, never the event batch.
use std::{
    fs,
    io::{self, Write},
    path::Path,
    thread,
    time::Duration,
};

fn retry(mut operation: impl FnMut() -> io::Result<()>) -> io::Result<()> {
    for delay in [20, 50, 100, 200, 400] {
        match operation() {
            Ok(()) => return Ok(()),
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::PermissionDenied
                        | io::ErrorKind::WouldBlock
                        | io::ErrorKind::Interrupted
                        | io::ErrorKind::ResourceBusy
                ) || matches!(e.raw_os_error(), Some(32 | 33)) =>
            {
                thread::sleep(Duration::from_millis(delay))
            }
            Err(e) => return Err(e),
        }
    }
    operation()
}

pub fn save(dir: &Path, data: &[u8], recording: bool) -> io::Result<()> {
    let temp = dir.join(if recording {
        "notes.capture.tmp"
    } else {
        "notes.edit.tmp"
    });
    let destination = dir.join("notes.json");
    retry(|| {
        let mut file = fs::File::create(&temp)?;
        file.write_all(data)?;
        file.sync_all()
    })?;
    retry(|| fs::rename(&temp, &destination)).map_err(|e| {
        io::Error::new(
            e.kind(),
            format!(
                "保存できません。未反映の内容は {} にあります。{e}",
                temp.display()
            ),
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn transient_lock_is_retried() {
        let mut attempts = 0;
        retry(|| {
            attempts += 1;
            if attempts == 1 {
                Err(io::Error::from_raw_os_error(32))
            } else {
                Ok(())
            }
        })
        .unwrap();
        assert_eq!(attempts, 2);
    }
    #[test]
    fn windows_reader_lock_does_not_lose_or_duplicate_rows() {
        use std::os::windows::fs::OpenOptionsExt;
        let serial = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("notes-lock-{serial}"));
        fs::create_dir(&dir).unwrap();
        let path = dir.join("notes.json");
        save(&dir, b"[]", true).unwrap();
        let lock = fs::OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(&path)
            .unwrap();
        let release = thread::spawn(move || {
            thread::sleep(Duration::from_millis(90));
            drop(lock)
        });
        save(&dir, b"[1]", true).unwrap();
        release.join().unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"[1]");
        assert!(!dir.join("notes.capture.tmp").exists());
        fs::remove_dir_all(dir).unwrap();
    }
}
