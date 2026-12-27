// SPDX-License-Identifier: GPL-3.0-or-later
//! Playing sound that's all there already, as from a file: nothing is held
//! back, and it falls silent the moment it's dropped.

use std::{
    io::{self, ErrorKind, Write},
    os::fd::AsRawFd,
    process::{Child, ChildStdin},
};

use super::spawn_pcm_sink;

#[derive(Debug)]
pub(crate) struct Direct {
    program: Child,
    pipe: ChildStdin,
}

impl Direct {
    /// Plays on the default output.
    pub(crate) fn open(rate: u32, channels: u16) -> io::Result<Direct> {
        let missing = || io::Error::new(ErrorKind::NotFound, "nothing here can play sound");
        let (mut program, _) = spawn_pcm_sink(rate, channels, None).ok_or_else(missing)?;
        let Some(pipe) = program.stdin.take() else { return Err(missing()) };
        // SAFETY: the pipe is open, and only its own flags change.
        unsafe {
            let flags = libc::fcntl(pipe.as_raw_fd(), libc::F_GETFL);
            libc::fcntl(pipe.as_raw_fd(), libc::F_SETFL, flags | libc::O_NONBLOCK);
        }
        Ok(Direct { program, pipe })
    }

    /// Plays 16-bit samples behind what was written before. What doesn't fit
    /// into the pipe is lost: the program hangs then.
    pub(crate) fn write(&mut self, samples: &[i16]) -> io::Result<()> {
        let bytes: Vec<u8> = samples.iter().flat_map(|sample| sample.to_le_bytes()).collect();
        match self.pipe.write_all(&bytes) {
            Err(error) if error.kind() == ErrorKind::WouldBlock => Ok(()),
            written => written,
        }
    }
}

impl Drop for Direct {
    fn drop(&mut self) {
        let _ = self.program.kill();
        let _ = self.program.wait();
    }
}
