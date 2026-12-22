use std::collections::VecDeque;
use std::process::Stdio;

use tokio::io::AsyncReadExt;
use tokio::process::Command;

/// Outcome of running a child process to completion.
pub struct RunResult {
    pub success: bool,
    /// Tail of stderr/stdout, useful for surfacing failure reasons to the UI.
    pub error_tail: String,
}

const ERROR_TAIL_LINES: usize = 25;

/// Longest single line kept in memory. ffmpeg echoes raw container metadata,
/// which can be invalid UTF-8 and can arrive without a newline; an unbounded
/// buffer would grow with the input.
const MAX_LINE_BYTES: usize = 8 * 1024;

/// Splits a byte stream into lines on `\n` and `\r`, decoding lossily and
/// dropping anything past `MAX_LINE_BYTES` so the pipe keeps draining.
struct LineSplitter {
    buf: Vec<u8>,
    after_cr: bool,
}

impl LineSplitter {
    fn new() -> Self {
        Self {
            buf: Vec::new(),
            after_cr: false,
        }
    }

    fn feed<F: FnMut(&str)>(&mut self, mut bytes: &[u8], on_line: &mut F) {
        while let Some((&first, rest)) = bytes.split_first() {
            if self.after_cr && first == b'\n' {
                // \r\n is one line break, not two: the \r already emitted it.
                bytes = rest;
                self.after_cr = false;
                continue;
            }
            self.after_cr = false;
            bytes = rest;
            if first == b'\n' || first == b'\r' {
                self.emit(on_line);
                self.after_cr = first == b'\r';
            } else if self.buf.len() < MAX_LINE_BYTES {
                self.buf.push(first);
            }
        }
    }

    fn finish<F: FnMut(&str)>(&mut self, on_line: &mut F) {
        if !self.buf.is_empty() {
            self.emit(on_line);
        }
        self.after_cr = false;
    }

    fn emit<F: FnMut(&str)>(&mut self, on_line: &mut F) {
        let line = String::from_utf8_lossy(&self.buf);
        on_line(line.as_ref());
        self.buf.clear();
    }
}

/// Run a command, forwarding every line of stdout *and* stderr to `on_line`
/// as it is produced. The closure is the place to parse progress.
///
/// Returns once the child exits. The last handful of output lines are kept so
/// a meaningful error can be shown when the process fails.
pub async fn run_with_progress<F>(cmd: &mut Command, mut on_line: F) -> std::io::Result<RunResult>
where
    F: FnMut(&str),
{
    let mut child = cmd
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()?;

    let mut stdout = child.stdout.take().expect("stdout piped");
    let mut stderr = child.stderr.take().expect("stderr piped");
    let mut out_split = LineSplitter::new();
    let mut err_split = LineSplitter::new();
    let mut out_buf = [0u8; 8192];
    let mut err_buf = [0u8; 8192];

    let mut tail: VecDeque<String> = VecDeque::with_capacity(ERROR_TAIL_LINES);
    let mut record = |line: &str| {
        on_line(line);
        if tail.len() == ERROR_TAIL_LINES {
            tail.pop_front();
        }
        tail.push_back(line.to_string());
    };

    let mut out_done = false;
    let mut err_done = false;
    loop {
        tokio::select! {
            res = stdout.read(&mut out_buf), if !out_done => match res {
                Ok(0) => {
                    out_done = true;
                    out_split.finish(&mut record);
                }
                Ok(n) => out_split.feed(&out_buf[..n], &mut record),
                Err(_) => {
                    out_done = true;
                    out_split.finish(&mut record);
                }
            },
            res = stderr.read(&mut err_buf), if !err_done => match res {
                Ok(0) => {
                    err_done = true;
                    err_split.finish(&mut record);
                }
                Ok(n) => err_split.feed(&err_buf[..n], &mut record),
                Err(_) => {
                    err_done = true;
                    err_split.finish(&mut record);
                }
            },
            else => break,
        }
    }
    drop(record);

    let status = child.wait().await?;
    Ok(RunResult {
        success: status.success(),
        error_tail: tail.into_iter().collect::<Vec<_>>().join("\n"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn carriage_returns_split_lines_and_crlf_does_not() {
        let mut split = LineSplitter::new();
        let mut lines = Vec::new();
        split.feed(
            b"out_time=00:00:01.000000\rout_time=00:00:02.000000\r\nlast\n",
            &mut |line| lines.push(line.to_string()),
        );
        split.finish(&mut |line| lines.push(line.to_string()));
        assert_eq!(
            lines,
            [
                "out_time=00:00:01.000000",
                "out_time=00:00:02.000000",
                "last"
            ]
        );
    }

    #[test]
    fn a_single_line_cannot_grow_without_bound() {
        let mut split = LineSplitter::new();
        let mut lines = Vec::new();
        split.feed(&vec![b'x'; MAX_LINE_BYTES * 4], &mut |line| {
            lines.push(line.len())
        });
        split.feed(b"\nafter\n", &mut |line| lines.push(line.len()));
        assert_eq!(lines, vec![MAX_LINE_BYTES, 5]);
    }

    #[tokio::test]
    async fn non_utf8_output_is_lossy_and_does_not_hide_later_errors() {
        let path = std::env::temp_dir().join(format!("tailor-test-{}", uuid::Uuid::new_v4()));
        std::fs::write(&path, b"\xffmetadata\n").unwrap();
        let mut cmd = Command::new("sh");
        cmd.arg("-c")
            .arg("cat \"$1\" >&2; printf 'real failure\\n' >&2; exit 1")
            .arg("sh")
            .arg(&path);
        let mut lines = Vec::new();
        let r = run_with_progress(&mut cmd, |line| lines.push(line.to_string()))
            .await
            .unwrap();
        std::fs::remove_file(&path).unwrap();
        assert!(!r.success);
        assert!(r.error_tail.contains("real failure"), "{}", r.error_tail);
        assert!(lines.iter().any(|l| l.contains('\u{FFFD}')), "{lines:?}");
    }

    #[tokio::test]
    async fn carriage_return_progress_reaches_the_callback() {
        let path = std::env::temp_dir().join(format!("tailor-test-{}", uuid::Uuid::new_v4()));
        std::fs::write(&path, b"first\rsecond\r").unwrap();
        let mut cmd = Command::new("sh");
        cmd.arg("-c").arg("cat \"$1\"").arg("sh").arg(&path);
        let mut lines = Vec::new();
        run_with_progress(&mut cmd, |line| lines.push(line.to_string()))
            .await
            .unwrap();
        std::fs::remove_file(&path).unwrap();
        assert_eq!(lines, ["first", "second"]);
    }

    #[tokio::test]
    async fn a_huge_line_without_newline_is_drained_bounded() {
        let mut cmd = Command::new("dd");
        cmd.args(["if=/dev/zero", "bs=1024", "count=300"]);
        let mut max_len = 0;
        run_with_progress(&mut cmd, |line| max_len = max_len.max(line.len()))
            .await
            .unwrap();
        assert!(max_len <= MAX_LINE_BYTES, "kept a {max_len}-byte line");
    }
}
