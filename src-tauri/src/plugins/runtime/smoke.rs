use super::*;
use crate::{
    app::session::Session, clipboard::history::History, launcher::{search, watch, window},
    platform, plugins::{self, Registry},
};
use std::time::{Duration, Instant};

// Run alone. Real WebView2 windows, isolated profiles, no input hooks, tray,
// auto-start, system clipboard, single-instance forwarding or user schedules.
#[test]
#[ignore = "interactive Windows session and release frontend required"]
fn isolated_webview_smoke() {
    let root = std::env::temp_dir().join(format!("wtools-smoke-{}-{}", std::process::id(),
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
    std::fs::create_dir(&root).unwrap();
    platform::TEST_CONFIG.set(root.clone()).unwrap();
    let mut context = tauri::generate_context!();
    let config = &mut context.config_mut().app.windows[0];
    config.create = false;
    let config = config.clone();
    let start = Instant::now();
    let code = tauri::Builder::default().any_thread()
        .manage(Mutex::new(Session::default()))
        .manage(Mutex::new(Registry::default()))
        .manage(History::default())
        .manage(Running::default())
        .manage(plugins::network::Requests::default())
        .register_asynchronous_uri_scheme_protocol(plugins::SCHEME, dispatch)
        .invoke_handler(tauri::generate_handler![search::search, search::row_icons, window::resize_launcher])
        .setup(move |app| {
            let handle = app.handle().clone();
            WebviewWindowBuilder::from_config(app, &config)?
                .data_directory(root.join("main")).visible(false).focused(false).build()?;
            watch::refresh_catalog(&handle, watch::CatalogRefresh::Periodic);
            std::thread::spawn(move || {
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| exercise(&handle, start)));
                handle.exit(if result.is_ok() { 0 } else { 1 });
            });
            Ok(())
        })
        .build(context).unwrap().run_return(|_, _| {});
    assert_eq!(code, 0);
}

fn exercise(app: &AppHandle, start: Instant) {
    let session = app.state::<Mutex<Session>>();
    while session.lock().unwrap().search.revision() == 0 {
        assert!(start.elapsed().as_secs() < 30, "no initial search");
        std::thread::sleep(Duration::from_millis(10));
    }
    println!("first search {:?} pid={}", start.elapsed(), std::process::id());
    let plugin = plugins::registry::tests::example();
    let package = Arc::new(Package::parse(&plugins::bundled::example_archive().unwrap()).unwrap());
    let seconds = std::env::var("WTOOLS_SMOKE_SECONDS").ok().and_then(|s| s.parse::<u64>().ok()).unwrap_or(15);
    let mut count = 0;
    let mut cycle = 0;
    loop {
        let view = ensure_window(app, plugin.clone(), package.clone(), None).unwrap();
        events::wait_ready(view.label(), 15_000).unwrap();
        if cycle % 10 == 0 {
            let summary = tauri::async_runtime::block_on(crate::settings::data::settings_data_summary(app.clone())).unwrap();
            let value = serde_json::to_value(summary).unwrap();
            let info = &value["runningPlugins"][0];
            assert_eq!(info["windows"], 1);
            println!("cycle={cycle} WebView2 private bytes={}", info["privateBytes"]);
        }
        let main = app.get_webview_window("main").unwrap();
        for query in ["jsb", "计算器", "test", ""] {
            let script = format!("const input=document.querySelector('.search-input'); if(input){{input.value={};input.dispatchEvent(new Event('input',{{bubbles:true}}));}}", json!(query));
            main.eval(format!("(()=>{{{script}}})()")).unwrap();
            std::thread::sleep(Duration::from_millis(250));
            count += 1;
        }
        view.destroy().unwrap();
        let closed = Instant::now();
        while !app.state::<Running>().labels().is_empty() {
            assert!(closed.elapsed().as_secs() < 5, "plugin cleanup timed out");
            std::thread::sleep(Duration::from_millis(20));
        }
        cycle += 1;
        if start.elapsed().as_secs() >= seconds { break; }
        std::thread::sleep(Duration::from_secs(2));
    }
    let mut index = crate::launcher::catalog::ShortcutIndex::read();
    let cached = crate::launcher::catalog::restore(&mut index).expect("no restored application index");
    let state = session.lock().unwrap();
    assert_eq!(cached.0.len(), state.catalog.entries().len());
    assert!(cached.0 == state.catalog.entries(), "restored entries differ from the live catalog");
    println!("elapsed={:?} cycles={cycle} inputs={count} revisions={} entries={}",
        start.elapsed(), state.search.revision(), state.catalog.entries().len());
    assert!(state.search.revision() > 1 && !state.catalog.entries().is_empty());
}
