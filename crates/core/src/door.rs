#[cfg(windows)]
use std::io::{Read, Write};
#[cfg(windows)]
use std::net::{TcpListener as Listener, TcpStream as Stream};
#[cfg(unix)]
use std::os::unix::net::{UnixListener as Listener, UnixStream as Stream};
use std::{
    fs, io,
    io::{BufRead, BufReader},
    net::Shutdown,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
};

use crate::{
    folder::make_private,
    mcp::{self, Tools},
};

// A private socket through which one bot reaches its tools. Dropping it shuts the bot out.
pub struct Door {
    path: PathBuf,
    closed: Arc<AtomicBool>,
}

impl Door {
    pub fn open(path: PathBuf, tools: Tools) -> io::Result<Self> {
        make_private(path.parent().unwrap_or(&path))?;
        let (listener, password) = bind(&path)?;
        let closed = Arc::new(AtomicBool::new(false));
        let (tools, shut) = (Arc::new(tools), closed.clone());
        thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(stream) = stream else { continue };
                if shut.load(Ordering::SeqCst) {
                    break;
                }
                let (tools, password) = (tools.clone(), password.clone());
                thread::spawn(move || {
                    let mut reader = BufReader::new(stream.try_clone()?);
                    if !admitted(&mut reader, &password)? {
                        return Ok(());
                    }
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
        _ = connect(&self.path);
        _ = fs::remove_file(&self.path);
    }
}

// Fails if the name is taken, rather than cutting off whoever has it.
#[cfg(unix)]
fn bind(path: &Path) -> io::Result<(Listener, String)> {
    Ok((Listener::bind(path)?, String::new()))
}

// Windows: a local port, with its address and a password in a file only this user can read.
#[cfg(windows)]
fn bind(path: &Path) -> io::Result<(Listener, String)> {
    let listener = Listener::bind("127.0.0.1:0")?;
    let password = crate::record::new_key()?;
    let mut file = fs::OpenOptions::new().write(true).create_new(true).open(path)?;
    write!(file, "{} {password}", listener.local_addr()?)?;
    Ok((listener, password))
}

#[cfg(unix)]
fn connect(door: &Path) -> io::Result<Stream> {
    Stream::connect(door)
}

#[cfg(windows)]
fn connect(door: &Path) -> io::Result<Stream> {
    let found = fs::read_to_string(door)?;
    let (address, password) = found.split_once(' ').ok_or_else(|| io::Error::other("no door"))?;
    let mut stream = Stream::connect(address)?;
    writeln!(stream, "{password}")?;
    Ok(stream)
}

// On a Mac the socket's private folder already keeps everyone else out.
#[cfg(unix)]
fn admitted(_: &mut impl BufRead, _: &str) -> io::Result<bool> {
    Ok(true)
}

// Any program on the PC can reach a local port, so the first line must be the password.
#[cfg(windows)]
fn admitted(reader: &mut impl BufRead, password: &str) -> io::Result<bool> {
    let mut line = String::new();
    reader.take(100).read_line(&mut line)?;
    Ok(line.trim_end() == password)
}

// Claude Code starts `numo relay <door>`, which only passes messages along.
pub fn relay(door: &Path) -> io::Result<()> {
    let mut stream = connect(door)?;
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
    use std::{io::Write, sync::mpsc};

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
        let mut stream = connect(door.path()).unwrap();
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
        assert!(connect(&path).is_err());
        fs::remove_dir_all(base).unwrap();
    }
}
