//! Android executable with GPUI's TestPlatform, simulated display, no GPU,
//! no Android Activity, no production font rasterizer and no native IME.
//! This exercises the real workbench entity and the real local SDK/SQLite.
use anyhow::{Context, Result, ensure};
use gpui::{TestAppContext, VisualTestContext, px, size};
use mcbtodo_android_owner as android;
use mcbtodo_client::{desk::DeskAction, model::WorkspacePaths};
use std::{cell::RefCell, rc::Rc};

fn frame(ui: &mut VisualTestContext, width: f32, height: f32, page: &str) -> Result<()> {
    let requested = size(px(width), px(height));
    ui.simulate_resize(requested);
    ui.run_until_parked();
    let (actual, quads) = ui.update(|window, cx| {
        window.simulate_next_frame(cx);
        window.refresh();
        window.draw(cx).clear(cx);
        (window.viewport_size(), window.painted_quads().len())
    });
    let title = ui.window_title().context("missing window title")?;
    println!("TestPlatform viewport={actual:?}, scene_quads={quads}, title={title}");
    ensure!(
        actual == requested,
        "viewport mismatch: expected {requested:?}"
    );
    ensure!(quads > 0, "the workbench produced no scene quads");
    ensure!(
        title.starts_with(&format!("mcbtodo · {page}")),
        "wrong active view: {title}"
    );
    ensure!(
        !title.contains("重连中") && !title.contains("无访问权限") && !title.contains("需处理"),
        "unexpected workbench status: {title}"
    );
    Ok(())
}

fn smoke() -> Result<()> {
    let dir = tempfile::tempdir_in(std::env::current_dir()?)?;
    let paths = WorkspacePaths::from_home(dir.path().canonicalize()?);
    let root = paths.vault_root();
    workbench::Appearance::initialize(&paths, None);
    let mut desk = android::open_or_create(&paths, root, chrono_tz::Asia::Shanghai)?;
    ensure!(desk.is_owner() && desk.can_write_work());
    desk.execute(DeskAction::Add("手机周视图验证".into()))?;
    let item = desk.view.rows[0].item.id;
    desk.execute(DeskAction::Focus(item))?;
    desk.execute(DeskAction::Schedule {
        start: "09:00".into(),
        end: "10:30".into(),
    })?;
    let block = desk.view.rows[0]
        .item
        .block
        .context("missing scheduled block")?;
    ensure!((block.end - block.start).num_minutes() == 90);
    println!("SDK ready, local SQLite workbench has one scheduled 90-minute item");
    let done = Rc::new(RefCell::new(None));
    let failed = done.clone();
    let cx = TestAppContext::single();
    cx.update(|cx| {
        workbench::open_android(
            cx,
            desk,
            workbench::Opening {
                week: true,
                ..Default::default()
            },
            workbench::AndroidHost {
                background: || {},
                notify: |_, _| {},
                request_notifications: || {},
                backup: || {},
                export_document: |_| {
                    Box::pin(async { anyhow::bail!("TestPlatform has no system document picker") })
                },
            },
            move |error| {
                *failed.borrow_mut() = Some(error);
            },
        );
    });
    cx.run_until_parked();
    if let Some(error) = done.take() {
        return Err(error.context("opening Android desktop on TestPlatform"));
    }
    let windows = cx.windows();
    println!("GPUI TestPlatform windows={}", windows.len());
    ensure!(windows.len() == 1, "expected exactly one workbench window");
    let mut ui = VisualTestContext::from_window(windows[0], &cx);
    frame(&mut ui, 390., 844., "工作台")?;
    frame(&mut ui, 844., 390., "工作台")?;
    if std::env::args().any(|arg| arg == "--keys") {
        ui.simulate_keystrokes("ctrl-shift-n");
        frame(&mut ui, 390., 844., "工作台")?;
        ensure!(cx.windows().len() == 1, "new view replaced native surface");
        ensure!(ui.debug_bounds("prev-view").is_some(), "missing view strip");
        ui.simulate_keystrokes("ctrl-,");
        frame(&mut ui, 390., 844., "设置")?;
        ui.simulate_keystrokes("ctrl-shift-tab");
        frame(&mut ui, 390., 844., "工作台")?;
        ui.simulate_keystrokes("ctrl-tab");
        frame(&mut ui, 844., 390., "设置")?;
        ui.simulate_keystrokes("escape ctrl-w");
        frame(&mut ui, 390., 844., "工作台")?;
        ensure!(ui.debug_bounds("prev-view").is_none(), "view did not close");
        ensure!(cx.windows().len() == 1, "native surface was closed");
        println!("PASS independent views, keyboard switch and close on one GPUI window");
        ui.simulate_keystrokes("ctrl-,");
        frame(&mut ui, 844., 390., "设置")?;
        ui.simulate_keystrokes("escape");
        frame(&mut ui, 390., 844., "工作台")?;
    }
    drop(ui);
    cx.quit();
    println!("PASS Android GPUI TestPlatform, no GPU or native screen");
    Ok(())
}

fn main() -> Result<()> {
    std::thread::Builder::new()
        .name("workbench-test".into())
        .stack_size(32 * 1024 * 1024)
        .spawn(smoke)?
        .join()
        .map_err(|_| anyhow::anyhow!("GPUI test thread panicked"))?
}
