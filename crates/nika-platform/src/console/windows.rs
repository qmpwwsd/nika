//! The Windows console: two modes and the output code page for raw mode, the window's size, and
//! input through `ReadConsoleW`.
//!
//! `std`'s stdin is not used: from knowledge, it takes `Ctrl-Z` as the end of the input.

use std::io;

use ::windows::Win32::Foundation::HANDLE;
use ::windows::Win32::System::Console::{
    CONSOLE_MODE, CONSOLE_SCREEN_BUFFER_INFO, DISABLE_NEWLINE_AUTO_RETURN, ENABLE_AUTO_POSITION,
    ENABLE_ECHO_INPUT, ENABLE_EXTENDED_FLAGS, ENABLE_INSERT_MODE, ENABLE_LINE_INPUT,
    ENABLE_PROCESSED_INPUT, ENABLE_PROCESSED_OUTPUT, ENABLE_QUICK_EDIT_MODE,
    ENABLE_VIRTUAL_TERMINAL_INPUT, ENABLE_VIRTUAL_TERMINAL_PROCESSING, FlushConsoleInputBuffer,
    GetConsoleMode, GetConsoleOutputCP, GetConsoleScreenBufferInfo, GetStdHandle, ReadConsoleW,
    STD_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, SetConsoleMode, SetConsoleOutputCP,
};

/// The code page of UTF-8.
const UTF_8: u32 = 65001;

#[allow(unsafe_code, reason = "a console call that takes a number")]
fn std_handle(which: STD_HANDLE) -> io::Result<HANDLE> {
    // SAFETY: `GetStdHandle` takes a number and no pointer. The handle belongs to the process and
    // is not closed here.
    Ok(unsafe { GetStdHandle(which) }?)
}

#[allow(unsafe_code, reason = "GetConsoleMode fills a mode this function owns")]
fn mode_of(handle: HANDLE) -> io::Result<CONSOLE_MODE> {
    let mut mode = CONSOLE_MODE::default();
    // SAFETY: `GetConsoleMode` writes one `CONSOLE_MODE` to the pointer.
    unsafe { GetConsoleMode(handle, &raw mut mode) }?;
    Ok(mode)
}

#[allow(
    unsafe_code,
    reason = "a console call that takes a handle and a number"
)]
fn set_mode(which: STD_HANDLE, mode: CONSOLE_MODE) -> io::Result<()> {
    let handle = std_handle(which)?;
    // SAFETY: `SetConsoleMode` takes a handle and a number; a wrong handle is an error.
    Ok(unsafe { SetConsoleMode(handle, mode) }?)
}

#[allow(unsafe_code, reason = "a console call that takes a number")]
fn set_code_page(code_page: u32) -> io::Result<()> {
    // SAFETY: `SetConsoleOutputCP` takes a number and no pointer.
    Ok(unsafe { SetConsoleOutputCP(code_page) }?)
}

/// The size of the window on stdout's screen buffer, which the buffer itself may exceed.
#[allow(unsafe_code, reason = "the call fills a struct this function owns")]
pub(super) fn size() -> Option<(u16, u16)> {
    let handle = std_handle(STD_OUTPUT_HANDLE).ok()?;
    let mut info = CONSOLE_SCREEN_BUFFER_INFO::default();
    // SAFETY: the call writes one `CONSOLE_SCREEN_BUFFER_INFO` to the pointer.
    unsafe { GetConsoleScreenBufferInfo(handle, &raw mut info) }.ok()?;
    let window = info.srWindow;
    let cells = |first: i16, last: i16| u16::try_from(i32::from(last) - i32::from(first) + 1).ok();
    Some((
        cells(window.Left, window.Right)?,
        cells(window.Top, window.Bottom)?,
    ))
}

/// The input mode of raw mode, from the mode the console had.
///
/// Quick edit, insert mode and auto position are touched only when that mode has
/// `ENABLE_EXTENDED_FLAGS`. A console that does not show the flag does not show the three either
/// (`src/host/getset.cpp` of microsoft/terminal), so a change to them could not be undone: without
/// the flag they stay as they are and the restore is exact. The cost: a quick edit that is on but
/// hidden stays on during raw mode and takes the mouse.
fn raw_input(saved: CONSOLE_MODE) -> CONSOLE_MODE {
    let mut off = ENABLE_LINE_INPUT | ENABLE_ECHO_INPUT | ENABLE_PROCESSED_INPUT;
    off |= ENABLE_QUICK_EDIT_MODE;
    if (saved & ENABLE_EXTENDED_FLAGS).0 == 0 {
        // From knowledge: any one of these bits makes the console take all three from the new
        // mode.
        off |= ENABLE_INSERT_MODE | ENABLE_AUTO_POSITION;
    }
    (saved & !off) | ENABLE_VIRTUAL_TERMINAL_INPUT
}

/// What the console had; dropping it sets it again.
pub(super) struct Saved {
    input: CONSOLE_MODE,
    output: CONSOLE_MODE,
    code_page: u32,
}

impl Saved {
    #[allow(unsafe_code, reason = "a console call with no argument")]
    pub(super) fn enter() -> io::Result<Self> {
        let input = mode_of(std_handle(STD_INPUT_HANDLE)?)?;
        let output = mode_of(std_handle(STD_OUTPUT_HANDLE)?)?;
        // SAFETY: `GetConsoleOutputCP` takes nothing.
        let code_page = unsafe { GetConsoleOutputCP() };
        if code_page == 0 {
            return Err(io::Error::last_os_error());
        }
        // From here on a failure drops `saved`, which puts all three back.
        let saved = Self {
            input,
            output,
            code_page,
        };
        set_mode(STD_INPUT_HANDLE, raw_input(input))?;
        set_mode(
            STD_OUTPUT_HANDLE,
            output
                | ENABLE_PROCESSED_OUTPUT
                | ENABLE_VIRTUAL_TERMINAL_PROCESSING
                | DISABLE_NEWLINE_AUTO_RETURN,
        )?;
        set_code_page(UTF_8)?;
        Ok(saved)
    }
}

/// Drops what was typed or pasted and not read, as `TCSAFLUSH` does on Unix: whatever reads the
/// console next, the user's shell, must not get it.
#[allow(unsafe_code, reason = "a console call that takes a handle")]
fn drop_unread() -> io::Result<()> {
    let handle = std_handle(STD_INPUT_HANDLE)?;
    // SAFETY: `FlushConsoleInputBuffer` takes a handle and no pointer; a wrong handle is an error.
    Ok(unsafe { FlushConsoleInputBuffer(handle) }?)
}

impl Drop for Saved {
    fn drop(&mut self) {
        // Each on its own: one that fails must not keep the others as they are, and a drop has
        // nobody to tell. The input goes first, while it is still raw.
        let _ = drop_unread();
        let _ = set_mode(STD_INPUT_HANDLE, self.input);
        let _ = set_mode(STD_OUTPUT_HANDLE, self.output);
        let _ = set_code_page(self.code_page);
    }
}

/// Reads UTF-16 from the console and gives it on as UTF-8.
#[derive(Default)]
pub(super) struct Input {
    queue: super::Utf8Queue,
}

impl Input {
    #[allow(unsafe_code, reason = "the call fills a buffer this function owns")]
    pub(super) fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        loop {
            let ready = self.queue.take(buf);
            if ready > 0 {
                return Ok(ready);
            }
            let mut units = [0_u16; 1024];
            let mut count = 0_u32;
            let handle = std_handle(STD_INPUT_HANDLE)?;
            // SAFETY: the call writes at most as many units as `units` has, which is the number
            // given, and their count to `count`.
            unsafe {
                ReadConsoleW(
                    handle,
                    units.as_mut_ptr().cast(),
                    u32::try_from(units.len()).unwrap_or(0),
                    &raw mut count,
                    None,
                )
            }?;
            let count = usize::try_from(count).unwrap_or(0);
            if count == 0 {
                return Ok(0);
            }
            self.queue.push(units.get(..count).unwrap_or(&units));
        }
    }
}

#[cfg(test)]
mod tests {
    use ::windows::Win32::System::Console::{
        ENABLE_AUTO_POSITION, ENABLE_ECHO_INPUT, ENABLE_EXTENDED_FLAGS, ENABLE_INSERT_MODE,
        ENABLE_LINE_INPUT, ENABLE_MOUSE_INPUT, ENABLE_PROCESSED_INPUT, ENABLE_QUICK_EDIT_MODE,
        ENABLE_VIRTUAL_TERMINAL_INPUT,
    };

    use super::raw_input;

    #[test]
    fn pos_raw_input_keeps_the_extended_flag_of_the_saved_mode() {
        let cooked = ENABLE_LINE_INPUT | ENABLE_ECHO_INPUT | ENABLE_PROCESSED_INPUT;
        let saved = cooked | ENABLE_EXTENDED_FLAGS | ENABLE_QUICK_EDIT_MODE | ENABLE_INSERT_MODE;
        assert_eq!(
            raw_input(saved),
            ENABLE_EXTENDED_FLAGS | ENABLE_INSERT_MODE | ENABLE_VIRTUAL_TERMINAL_INPUT
        );
    }

    #[test]
    fn neg_raw_input_sends_no_private_bit_without_the_extended_flag() {
        let private = ENABLE_QUICK_EDIT_MODE | ENABLE_INSERT_MODE | ENABLE_AUTO_POSITION;
        let saved = ENABLE_LINE_INPUT | ENABLE_MOUSE_INPUT | private;
        assert_eq!(
            raw_input(saved),
            ENABLE_MOUSE_INPUT | ENABLE_VIRTUAL_TERMINAL_INPUT
        );
    }
}
