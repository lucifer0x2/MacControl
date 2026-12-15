use super::*;
use std::os::unix::fs::PermissionsExt;
use std::thread::JoinHandle;

const LONG: Duration = Duration::from_secs(60);

/// What a program started with this environment would make of it.
fn invitation(door: &Door) -> Invitation {
    let [(_, socket), (_, token)] = door.environment().try_into().unwrap();
    Invitation { socket: socket.into(), token: token.into() }
}

fn waiting(door: Door) -> (UnixStream, JoinHandle<io::Result<UnixStream>>) {
    let (call_off, called_off) = UnixStream::pair().unwrap();
    (call_off, std::thread::spawn(move || door.wait(LONG, &called_off)))
}

/// Waits for the stream's other side to close it without a word.
fn is_turned_away(mut stream: UnixStream) -> bool {
    !matches!(stream.read(&mut [0]), Ok(1..))
}

#[test]
fn the_program_with_the_token_comes_in_and_takes_the_door_with_it() {
    let door = Door::new().unwrap();
    let directory = door.directory.clone();
    assert_eq!(std::fs::metadata(&directory).unwrap().permissions().mode() & 0o777, 0o700);
    let (first, second) = (invitation(&door), invitation(&door));
    let (_call_off, viewer) = waiting(door);
    let mut program = first.accept().unwrap();
    let mut viewer = viewer.join().unwrap().unwrap();
    program.write_all(b"hello").unwrap();
    let mut said = [0; 5];
    viewer.read_exact(&mut said).unwrap();
    assert_eq!(&said, b"hello");
    assert!(!directory.exists());
    assert!(second.accept().is_err(), "the token is good for one connection");
}

#[test]
fn who_has_no_token_or_a_wrong_one_is_turned_away_and_the_right_one_still_comes_in() {
    let door = Door::new().unwrap();
    let right = invitation(&door);
    let strangers = ["0".repeat(TOKEN_LEN), String::new(), right.token.to_str().unwrap()[1..].to_string()];
    let (_call_off, viewer) = waiting(door);
    for token in strangers {
        let stream = Invitation { socket: right.socket.clone(), token: token.into() }.accept().unwrap();
        // Ends the wait for the rest of the token. It fails where the whole of a
        // wrong one has been read and the stream is closed already.
        let _ = stream.shutdown(std::net::Shutdown::Write);
        assert!(is_turned_away(stream));
    }
    let _program = right.accept().unwrap();
    assert!(viewer.join().unwrap().is_ok());
}

#[test]
fn a_program_that_never_comes_is_waited_for_so_long_and_no_longer() {
    let door = Door::new().unwrap();
    let directory = door.directory.clone();
    let (_call_off, called_off) = UnixStream::pair().unwrap();
    let error = door.wait(Duration::from_millis(5), &called_off).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::TimedOut);
    assert!(!directory.exists());
}

#[test]
fn the_wait_can_be_called_off() {
    let door = Door::new().unwrap();
    let directory = door.directory.clone();
    let (call_off, viewer) = waiting(door);
    drop(call_off);
    assert_eq!(viewer.join().unwrap().unwrap_err().kind(), io::ErrorKind::Interrupted);
    assert!(!directory.exists());
}

#[test]
fn a_directory_too_deep_for_a_socket_is_passed_over() {
    let deep = std::env::temp_dir().join("d".repeat(100));
    assert!(Door::below(std::slice::from_ref(&deep)).is_err());
    let door = Door::below(&[deep, PathBuf::from("/tmp")]).unwrap();
    assert!(door.directory.starts_with("/tmp"));
    let socket = &door.environment()[0].1;
    assert!(socket.len() <= LONGEST_PATH && Path::new(socket).exists());
}

#[test]
fn tokens_differ_and_are_compared_whole() {
    let (a, b) = (new_token().unwrap(), new_token().unwrap());
    assert_eq!(a.len(), TOKEN_LEN);
    assert_ne!(a, b);
    assert!(equal(a.as_bytes(), a.clone().as_bytes()));
    assert!(!equal(a.as_bytes(), b.as_bytes()) && !equal(a.as_bytes(), &a.as_bytes()[1..]) && !equal(b"", b"x"));
}
