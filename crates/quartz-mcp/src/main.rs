#[cfg(windows)]
mod stdio {
    use std::{
        pin::Pin,
        task::{Context, Poll},
    };
    use tokio::{
        io::{AsyncRead, ReadBuf, Stdin},
        sync::oneshot,
    };

    #[derive(Debug)]
    pub(super) struct EofReader {
        pub inner: Stdin,
        pub eof: Option<oneshot::Sender<()>>,
    }
    impl AsyncRead for EofReader {
        fn poll_read(
            mut self: Pin<&mut Self>,
            context: &mut Context<'_>,
            buffer: &mut ReadBuf<'_>,
        ) -> Poll<std::io::Result<()>> {
            let filled = buffer.filled().len();
            let has_space = buffer.remaining() > 0;
            let result = Pin::new(&mut self.inner).poll_read(context, buffer);
            if has_space
                && matches!(&result, Poll::Ready(Ok(())))
                && buffer.filled().len() == filled
                && let Some(sender) = self.eof.take()
            {
                let _ = sender.send(());
            }
            result
        }
    }
}

#[cfg(windows)]
fn main() -> std::process::ExitCode {
    use rmcp::ServiceExt;
    use std::time::Duration;

    let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
        .enable_io()
        .enable_time()
        .max_blocking_threads(2)
        .build()
    else {
        eprintln!("component=quartz-mcp event=runtime_failed");
        return std::process::ExitCode::FAILURE;
    };
    let result = runtime.block_on(async {
        let (eof_tx, eof_rx) = tokio::sync::oneshot::channel();
        let reader = stdio::EofReader {
            inner: tokio::io::stdin(),
            eof: Some(eof_tx),
        };
        let session = async {
            let service = quartz_mcp::QuartzMcp::new()
                .serve((reader, tokio::io::stdout()))
                .await
                .map_err(|_| ())?;
            service.waiting().await.map_err(|_| ())?;
            Ok::<(), ()>(())
        };
        let eof_deadline = async {
            let _ = eof_rx.await;
            tokio::time::sleep(Duration::from_secs(6)).await;
        };
        tokio::select! { result = session => result, () = eof_deadline => Err(()) }
    });
    runtime.shutdown_timeout(Duration::from_millis(500));
    if result.is_err() {
        eprintln!("component=quartz-mcp event=transport_failed");
    }
    if result.is_ok() {
        std::process::ExitCode::SUCCESS
    } else {
        std::process::ExitCode::FAILURE
    }
}

#[cfg(not(windows))]
fn main() -> std::process::ExitCode {
    eprintln!("component=quartz-mcp event=unsupported_platform");
    std::process::ExitCode::FAILURE
}
