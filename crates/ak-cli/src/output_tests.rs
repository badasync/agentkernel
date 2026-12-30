use std::io::{self, Write};

use super::write_output;

struct FailingWriter;

impl Write for FailingWriter {
    fn write(&mut self, _buffer: &[u8]) -> io::Result<usize> {
        Err(io::Error::new(io::ErrorKind::BrokenPipe, "closed"))
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[test]
fn output_errors_are_returned_without_panicking() {
    let error = write_output(FailingWriter, "human output").unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::BrokenPipe);
}
