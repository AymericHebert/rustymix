//! The named pipe that rustydeck opens. Only programs of the same Windows user can, and none on another PC.

use std::io;
use std::time::Duration;

use windows::Win32::Foundation::{ERROR_IO_PENDING, ERROR_PIPE_CONNECTED, HANDLE, HLOCAL, INVALID_HANDLE_VALUE, LocalFree, WAIT_OBJECT_0};
use windows::Win32::Security::Authorization::{
    ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows::Win32::Security::{GetTokenInformation, PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES, TOKEN_QUERY, TOKEN_USER, TokenUser};
use windows::Win32::Storage::FileSystem::{FILE_FLAG_OVERLAPPED, PIPE_ACCESS_DUPLEX, ReadFile, WriteFile};
use windows::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
use windows::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_WAIT,
};
use windows::Win32::System::RemoteDesktop::ProcessIdToSessionId;
use windows::Win32::System::Threading::{CreateEventW, GetCurrentProcess, GetCurrentProcessId, INFINITE, OpenProcessToken, WaitForSingleObject};
use windows::core::{HSTRING, Owned, PWSTR};

/// One rustydeck, and another that is just taking its place.
const MOST: u32 = 4;
/// An icon fits.
const ROOM: u32 = 64 * 1024;
/// A rustydeck that takes nothing for so long has stopped.
const PATIENCE: Duration = Duration::from_secs(5);

/// Something Windows does meanwhile. It writes to these places until it is done, so they stay where they are and `Pipe` ends it
/// before they go.
struct Doing {
    how: Box<OVERLAPPED>,
    event: Owned<HANDLE>,
}

impl Doing {
    fn new() -> io::Result<Self> {
        let event = unsafe { Owned::new(CreateEventW(None, true, false, None)?) };
        Ok(Doing { how: Box::new(OVERLAPPED { hEvent: *event, ..Default::default() }), event })
    }

    /// How many bytes it was, or `None` if it takes longer than `wait` milliseconds.
    fn end(&self, pipe: HANDLE, wait: u32) -> io::Result<Option<usize>> {
        unsafe {
            if WaitForSingleObject(*self.event, wait) != WAIT_OBJECT_0 {
                return Ok(None);
            }
            let mut count = 0;
            GetOverlappedResult(pipe, &*self.how, &mut count, false)?;
            Ok(Some(count as usize))
        }
    }

    fn give_up(&self, pipe: HANDLE) {
        unsafe {
            let _ = CancelIoEx(pipe, Some(&*self.how));
            let mut count = 0;
            let _ = GetOverlappedResult(pipe, &*self.how, &mut count, true);
        }
    }
}

/// Whether it was started. (It may be done already, and then says so the same way.)
fn started(r: windows::core::Result<()>) -> io::Result<()> {
    match r {
        Err(e) if e.code() != ERROR_IO_PENDING.to_hresult() => Err(e.into()),
        _ => Ok(()),
    }
}

pub struct Pipe {
    pipe: Owned<HANDLE>,
    reading: Doing,
    /// Windows is filling `some` just now.
    under_way: bool,
    some: Box<[u8; 1024]>,
}

// SAFETY: the handles and the places that Windows writes to belong to this one thing, and go with it to its thread
unsafe impl Send for Pipe {}

/// Each Windows session has a RustyMix of its own.
pub fn name() -> String {
    let mut session = 0;
    let _ = unsafe { ProcessIdToSessionId(GetCurrentProcessId(), &mut session) };
    format!(r"\\.\pipe\rustymix-{session}")
}

/// "Only this user", in Windows' own words. What the last part says is who it is, as a number.
fn only_me() -> io::Result<String> {
    unsafe {
        let mut token = HANDLE::default();
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token)?;
        let token = Owned::new(token);
        // (the size is that of a user with its number behind it)
        let (mut user, mut len) = ([0u64; 32], 0);
        GetTokenInformation(*token, TokenUser, Some(user.as_mut_ptr().cast()), size_of_val(&user) as u32, &mut len)?;
        let mut sid = PWSTR::null();
        ConvertSidToStringSidW((*user.as_ptr().cast::<TOKEN_USER>()).User.Sid, &mut sid)?;
        let text = sid.to_string();
        let _ = LocalFree(Some(HLOCAL(sid.0.cast())));
        Ok(format!("D:P(A;;GA;;;{})", text.map_err(io::Error::other)?))
    }
}

impl Pipe {
    /// Waits for somebody to connect.
    pub fn wait() -> io::Result<Pipe> {
        unsafe {
            let mut who = PSECURITY_DESCRIPTOR::default();
            ConvertStringSecurityDescriptorToSecurityDescriptorW(&HSTRING::from(only_me()?), SDDL_REVISION_1, &mut who, None)?;
            let rights = SECURITY_ATTRIBUTES { nLength: size_of::<SECURITY_ATTRIBUTES>() as u32, lpSecurityDescriptor: who.0, ..Default::default() };
            let how = PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS;
            let pipe = CreateNamedPipeW(
                &HSTRING::from(name()),
                PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED,
                how,
                MOST,
                ROOM,
                ROOM,
                0,
                Some(&rights),
            );
            // (before anything else can fail)
            let made = if pipe == INVALID_HANDLE_VALUE { Err(io::Error::last_os_error()) } else { Ok(Owned::new(pipe)) };
            let _ = LocalFree(Some(HLOCAL(who.0)));
            let pipe = Pipe { pipe: made?, reading: Doing::new()?, under_way: false, some: Box::new([0; 1024]) };

            let mut coming = Doing::new()?;
            match ConnectNamedPipe(*pipe.pipe, Some(&mut *coming.how)) {
                // it was faster
                Err(e) if e.code() == ERROR_PIPE_CONNECTED.to_hresult() => {}
                r => {
                    started(r)?;
                    coming.end(*pipe.pipe, INFINITE)?;
                }
            }
            Ok(pipe)
        }
    }
}

impl super::Line for Pipe {
    fn read(&mut self, wait: Duration, to: &mut Vec<u8>) -> io::Result<()> {
        if !self.under_way {
            started(unsafe { ReadFile(*self.pipe, Some(&mut self.some[..]), None, Some(&mut *self.reading.how)) })?;
            self.under_way = true;
        }
        let ended = self.reading.end(*self.pipe, wait.as_millis() as u32);
        self.under_way = matches!(ended, Ok(None));
        if let Some(count) = ended? {
            to.extend(&self.some[..count]);
        }
        Ok(())
    }

    fn write(&mut self, mut bytes: &[u8]) -> io::Result<()> {
        while !bytes.is_empty() {
            let mut writing = Doing::new()?;
            started(unsafe { WriteFile(*self.pipe, Some(bytes), None, Some(&mut *writing.how)) })?;
            match writing.end(*self.pipe, PATIENCE.as_millis() as u32)? {
                Some(count) => bytes = &bytes[count..],
                None => {
                    writing.give_up(*self.pipe);
                    return Err(io::ErrorKind::TimedOut.into());
                }
            }
        }
        Ok(())
    }
}

impl Drop for Pipe {
    fn drop(&mut self) {
        if self.under_way {
            self.reading.give_up(*self.pipe);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs::OpenOptions;
    use std::io::{BufRead as _, BufReader, Write as _};

    use super::*;
    use crate::model::Config;
    use crate::shared::Shared;

    #[test]
    fn rustydeck_can_connect_and_connect_again() {
        let shared = Shared::new(Config::default());
        crate::link::spawn(shared.clone());
        for volume in [0.25, 0.75] {
            let open = || OpenOptions::new().read(true).write(true).open(name());
            let pipe = (0..100).find_map(|_| open().map_err(|_| std::thread::sleep(Duration::from_millis(50))).ok()).expect("the pipe is there");
            let mut lines = BufReader::new(pipe);
            let mut next = || {
                let mut text = String::new();
                lines.read_line(&mut text).unwrap();
                text
            };
            assert!(next().contains(r#""type":"hello""#));
            assert!(next().contains(r#""type":"mixer""#));
            let question = format!("{{\"type\":\"set\",\"n\":5,\"channel\":\"game\",\"volume\":{volume}}}\n");
            lines.get_mut().write_all(question.as_bytes()).unwrap();
            let mut answer = String::new();
            lines.read_line(&mut answer).unwrap();
            assert!(answer.contains(r#""ok":true"#), "{answer}");
            assert_eq!(shared.lock().config.channels[0].volume, volume);
        }
    }

    #[test]
    fn nobody_else_may_open_it() {
        let words = only_me().unwrap();
        assert!(words.starts_with("D:P(A;;GA;;;S-1-5-") && words.matches('(').count() == 1, "{words}");
    }
}
