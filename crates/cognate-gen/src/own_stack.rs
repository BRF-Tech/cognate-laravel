//! The generators run on a thread of their own, with a stack of a known size.
//!
//! The syntax tree, the translation and the renderers are recursive: how deep they go follows the
//! PHP app. The caller's stack is whatever its thread got (8 MiB on Linux's main thread, 1 MiB on
//! Windows', 2 MiB on a thread Rust starts), and running out of it aborts the process.

use std::panic::resume_unwind;
use std::thread;

use crate::{Error, Result};

/// As the audit's scanner. Only address space: the system backs the pages the generators touch.
const STACK: usize = 256 * 1024 * 1024;

/// Runs `work` on a thread with a stack of [`STACK`] bytes and waits for it. A panic of `work`
/// goes on in the caller with the same payload; `Err`: the thread couldn't be started.
pub fn run<T: Send>(work: impl FnOnce() -> T + Send) -> Result<T> {
    let caller = thread::current();
    thread::scope(|scope| {
        // The caller's name, so a panic's message names the thread it always named.
        let worker = thread::Builder::new()
            .name(caller.name().unwrap_or("generate").to_owned())
            .stack_size(STACK)
            .spawn_scoped(scope, work)
            .map_err(|e| Error::new(format!("can't start the generator's thread: {e}")))?;
        Ok(worker.join().unwrap_or_else(|panic| resume_unwind(panic)))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Uses at least `kib` KiB of the stack it runs on.
    fn deep(kib: usize) -> usize {
        let frame = std::hint::black_box([1u8; 1024]);
        if kib <= 1 {
            usize::from(frame[0])
        } else {
            deep(kib - 1) + usize::from(std::hint::black_box(&frame)[1023])
        }
    }

    #[test]
    fn the_callers_stack_doesnt_limit_the_work() {
        let small = thread::Builder::new().stack_size(256 * 1024);
        let answer = small.spawn(|| run(|| deep(16 * 1024)).unwrap()).unwrap();
        assert_eq!(answer.join().unwrap(), 16 * 1024);
    }

    #[test]
    fn a_panic_reaches_the_caller_as_it_was() {
        #[derive(Debug, PartialEq)]
        struct Row(u32);
        fn payload(work: fn()) -> Box<dyn std::any::Any + Send> {
            std::panic::catch_unwind(|| run(work)).expect_err("the panic goes on")
        }
        // A literal message is a `&str`, one formatted while it runs a `String`.
        let text = payload(|| panic!("a row"));
        assert_eq!(text.downcast_ref::<&str>(), Some(&"a row"));
        let formatted = payload(|| panic!("row {}", std::hint::black_box(7)));
        assert_eq!(
            formatted.downcast_ref::<String>().map(String::as_str),
            Some("row 7")
        );
        let other = payload(|| std::panic::panic_any(Row(7)));
        assert_eq!(other.downcast_ref::<Row>(), Some(&Row(7)));
    }

    #[test]
    fn the_work_runs_under_the_callers_name() {
        let named = thread::Builder::new().name("caller".to_owned());
        let name = named.spawn(|| run(|| thread::current().name().map(str::to_owned)).unwrap());
        assert_eq!(name.unwrap().join().unwrap().as_deref(), Some("caller"));
    }
}
