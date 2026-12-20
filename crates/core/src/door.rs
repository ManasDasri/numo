use std::{
    fs, io,
    io::BufReader,
    net::Shutdown,
    os::unix::{
        fs::PermissionsExt,
        net::{UnixListener, UnixStream},
    },
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
};

use crate::mcp::{self, Tools};

// A private socket through which one bot reaches its tools. Dropping it shuts the bot out.
pub struct Door {
    path: PathBuf,
    closed: Arc<AtomicBool>,
}

impl Door {
    pub fn open(path: PathBuf, tools: Tools) -> io::Result<Self> {
        let folder = path.parent().unwrap_or(&path);
        fs::create_dir_all(folder)?;
        fs::set_permissions(folder, fs::Permissions::from_mode(0o700))?;
        // Fails if the name is taken, rather than cutting off whoever has it.
        let listener = UnixListener::bind(&path)?;
        let closed = Arc::new(AtomicBool::new(false));
        let (tools, shut) = (Arc::new(tools), closed.clone());
        thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(stream) = stream else { continue };
                if shut.load(Ordering::SeqCst) {
                    break;
                }
                let tools = tools.clone();
                thread::spawn(move || {
                    let reader = BufReader::new(stream.try_clone()?);
                    mcp::serve(tools, reader, stream)
                });
            }
        });
        Ok(Self { path, closed })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for Door {
    fn drop(&mut self) {
        self.closed.store(true, Ordering::SeqCst);
        _ = UnixStream::connect(&self.path);
        _ = fs::remove_file(&self.path);
    }
}

// Claude Code starts `numo relay <door>`, which only passes messages along.
pub fn relay(door: &Path) -> io::Result<()> {
    let mut stream = UnixStream::connect(door)?;
    let mut outgoing = stream.try_clone()?;
    thread::spawn(move || {
        _ = io::copy(&mut io::stdin(), &mut outgoing);
        _ = outgoing.shutdown(Shutdown::Write);
    });
    io::copy(&mut stream, &mut io::stdout())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::{
        io::{BufRead, Write},
        sync::mpsc,
    };

    use serde_json::{Value, json};

    use super::*;
    use crate::{folder::tests::scratch, read::Content};

    #[test]
    fn a_slow_call_does_not_block_the_next_one() {
        let base = scratch("door");
        let (release, wait) = mpsc::channel::<()>();
        let wait = std::sync::Mutex::new(wait);
        let tools = Tools {
            list: json!([]),
            call: Box::new(move |name, _| match name {
                "slow" => {
                    wait.lock().unwrap().recv().unwrap();
                    Ok(Content::Text("slow done".into()))
                }
                "fast" => Ok(Content::Text("fast done".into())),
                _ => Err("no such tool".into()),
            }),
        };
        let door = Door::open(base.join("a.sock"), tools).unwrap();
        let mut stream = UnixStream::connect(door.path()).unwrap();
        for request in [
            r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"slow"}}"#,
            r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
            "not json",
            r#"{"jsonrpc":"2.0","id":2,"method":"ping"}"#,
        ] {
            writeln!(stream, "{request}").unwrap();
        }
        let mut lines = BufReader::new(stream.try_clone().unwrap()).lines();
        let mut next = || serde_json::from_str::<Value>(&lines.next().unwrap().unwrap()).unwrap();
        assert_eq!(next()["error"]["code"], -32700);
        assert_eq!(next()["id"], 2);

        writeln!(
            stream,
            r#"{{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{{"name":"shell"}}}}"#
        )
        .unwrap();
        assert_eq!(next()["result"]["isError"], true);
        release.send(()).unwrap();
        assert_eq!(next()["result"]["content"][0]["text"], "slow done");

        let path = door.path().to_path_buf();
        drop(door);
        assert!(UnixStream::connect(path).is_err());
        fs::remove_dir_all(base).unwrap();
    }
}
