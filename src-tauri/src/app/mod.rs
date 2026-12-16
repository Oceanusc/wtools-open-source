pub(crate) mod session;
pub(crate) mod startup;
pub(crate) mod tray;
pub(crate) mod updates;

// Restart a failed listener with bounded backoff. A normal return means shutdown.
pub(crate) fn supervise(name: &'static str, mut run: impl FnMut() + Send + 'static) {
    std::thread::spawn(move || {
        let mut delay = 1;
        loop {
            let started = std::time::Instant::now();
            if std::panic::catch_unwind(std::panic::AssertUnwindSafe(&mut run)).is_ok() { break; }
            if started.elapsed().as_secs() >= 60 { delay = 1; }
            crate::settings::debug::push_debug_log(&format!("{name}异常中断，{delay} 秒后重试"));
            std::thread::sleep(std::time::Duration::from_secs(delay));
            delay = (delay * 2).min(60);
        }
    });
}
