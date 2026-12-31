//! [`Read`] doubles for tests, the reading side of `test_writers`.

use std::io::{Read, Result};
use std::sync::atomic::{AtomicBool, Ordering};

/// An input that ends while Ctrl+C is being handled, as a pipe does when the interrupt also
/// stops the program that feeds it: the first read sets the flag and returns 0.
pub struct EndsOnInterrupt<'a>(pub &'a AtomicBool);

impl Read for EndsOnInterrupt<'_> {
    fn read(&mut self, _: &mut [u8]) -> Result<usize> {
        self.0.store(true, Ordering::Relaxed);
        Ok(0)
    }
}
