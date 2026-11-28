//! The service thread.
//!
//! RustCFML runs each request on a synchronous worker thread with no async
//! runtime, and Rig is async all the way down. So every network operation
//! runs on one dedicated thread that owns a current-thread tokio runtime, and
//! the CFML thread waits for its answer on a channel with a deadline.
//!
//! One thread does not mean one request at a time: each operation is its own
//! task, and they interleave on I/O. What the thread buys is that no CFML
//! thread ever needs a runtime of its own, and nothing async ever touches a
//! `Ctx` (which is `!Send` and must stay on the thread that got it).

use std::future::Future;
use std::sync::mpsc::{channel, RecvTimeoutError};
use std::sync::OnceLock;
use std::time::Duration;

use crate::types::{AiError, ErrorKind};

static HANDLE: OnceLock<Result<tokio::runtime::Handle, String>> = OnceLock::new();

/// The runtime's handle, starting the thread on first use.
pub fn handle() -> Result<&'static tokio::runtime::Handle, AiError> {
    HANDLE
        .get_or_init(|| {
            let (tx, rx) = channel();
            let spawned = std::thread::Builder::new()
                .name("ai-service".into())
                .spawn(move || {
                    let rt = match tokio::runtime::Builder::new_current_thread()
                        .enable_all()
                        .build()
                    {
                        Ok(rt) => rt,
                        Err(e) => {
                            let _ = tx.send(Err(format!(
                                "could not start the AI extension runtime: {e}"
                            )));
                            return;
                        }
                    };
                    let _ = tx.send(Ok(rt.handle().clone()));
                    // Park here for the life of the process, driving every
                    // task spawned through the handle.
                    rt.block_on(std::future::pending::<()>());
                });
            if let Err(e) = spawned {
                return Err(format!(
                    "could not start the AI extension service thread: {e}"
                ));
            }
            rx.recv().unwrap_or_else(|_| {
                Err("the AI extension service thread died while starting".into())
            })
        })
        .as_ref()
        .map_err(|e| AiError::config(e.clone()))
}

/// Run `fut` on the service thread and wait for it, at most `deadline`.
///
/// On timeout the task is aborted, which drops the in-flight HTTP request, so
/// a slow provider cannot keep working for a caller that has given up.
pub fn block_on<T, F>(fut: F, deadline: Duration, what: &str) -> Result<T, AiError>
where
    T: Send + 'static,
    F: Future<Output = Result<T, AiError>> + Send + 'static,
{
    let (tx, rx) = channel();
    let task = handle()?.spawn(async move {
        let _ = tx.send(fut.await);
    });
    match rx.recv_timeout(deadline) {
        Ok(result) => result,
        Err(RecvTimeoutError::Timeout) => {
            task.abort();
            Err(timeout_error(what, deadline))
        }
        Err(RecvTimeoutError::Disconnected) => Err(AiError::new(
            ErrorKind::Provider,
            format!("{what} failed: the task stopped without an answer (it panicked)"),
        )),
    }
}

pub fn timeout_error(what: &str, deadline: Duration) -> AiError {
    AiError::new(
        ErrorKind::Timeout,
        format!("{what} timed out after {}ms", deadline.as_millis()),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_slow_task_times_out_instead_of_hanging() {
        let r: Result<(), AiError> = block_on(
            async {
                tokio::time::sleep(Duration::from_secs(5)).await;
                Ok(())
            },
            Duration::from_millis(50),
            "sleep",
        );
        let e = r.unwrap_err();
        assert_eq!(e.kind, ErrorKind::Timeout);
        assert!(e.message.contains("50ms"));
    }

    #[test]
    fn tasks_interleave_on_the_one_thread() {
        // Two slow tasks started together finish in about the time of one.
        let started = std::time::Instant::now();
        let a = std::thread::spawn(|| {
            block_on(
                async {
                    tokio::time::sleep(Duration::from_millis(200)).await;
                    Ok(1)
                },
                Duration::from_secs(5),
                "a",
            )
        });
        let b = block_on(
            async {
                tokio::time::sleep(Duration::from_millis(200)).await;
                Ok(2)
            },
            Duration::from_secs(5),
            "b",
        );
        assert_eq!(a.join().unwrap().unwrap() + b.unwrap(), 3);
        assert!(started.elapsed() < Duration::from_millis(390));
    }
}
