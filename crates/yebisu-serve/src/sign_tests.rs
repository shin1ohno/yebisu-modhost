use std::{
    io::{Read, Write},
    os::unix::net::UnixStream,
    thread,
    time::{Duration, Instant},
};

use super::*;

type Test<T = ()> = std::result::Result<T, Box<dyn std::error::Error>>;

const SILENCE: Duration = Duration::from_millis(300);

/// A client on a slow line that says nothing while a picture arrives, then one
/// that is gone.
#[test]
fn a_client_that_takes_something_is_there() -> Test {
    let (mut ours, mut theirs) = UnixStream::pair()?;
    ours.set_read_timeout(Some(SILENCE))?;
    let sign = Sign::default();
    let mut input = Patient {
        stream: ours.try_clone()?,
        sign: sign.clone(),
        silence: SILENCE,
    };
    let writer = thread::spawn(move || sign.write_all(&mut ours, &vec![7; 2 << 20]));
    let start = Instant::now();
    let client = thread::spawn(move || -> Result<UnixStream> {
        let mut part = vec![0; 64 << 10];
        for _ in 0..32 {
            theirs.read_exact(&mut part)?;
            thread::sleep(Duration::from_millis(50));
        }
        theirs.write_all(b"!")?;
        Ok(theirs)
    });
    let mut word = [0];
    input.read_exact(&mut word)?;
    assert!(start.elapsed() > SILENCE * 4);
    writer.join().map_err(|_| "the writer failed")??;
    let client = client.join().map_err(|_| "the client failed")??;
    // Nothing moves any more.
    let start = Instant::now();
    let error = input.read(&mut word).err().ok_or("it waits for ever")?;
    assert!(matches!(
        error.kind(),
        ErrorKind::WouldBlock | ErrorKind::TimedOut
    ));
    assert!(start.elapsed() < SILENCE * 10);
    drop(client);
    Ok(())
}
