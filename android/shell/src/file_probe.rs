//! Synthetic-package-only paths. Never route test files into an account.
use super::*;
pub(super) fn run(code: i32) {
    let _ = std::thread::Builder::new()
        .name("file-prompt-test".into())
        .spawn(move || {
            if matches!(code, 134 | 136) {
                let pick = gpui_mobile::android::document_picker::prompt(
                    gpui_mobile::gpui::PathPromptOptions {
                        files: true,
                        directories: false,
                        multiple: code == 134,
                        prompt: None,
                    },
                );
                match futures::executor::block_on(pick) {
                    Ok(Ok(Some(paths))) => {
                        let count = paths.len();
                        let bytes = paths
                            .iter()
                            .filter_map(|p| p.metadata().ok())
                            .map(|m| m.len())
                            .sum::<u64>();
                        let safe = paths.iter().all(|p| {
                            p.is_file()
                                && p.parent()
                                    .and_then(|d| d.parent())
                                    .is_some_and(|d| d == std::env::temp_dir())
                        });
                        log::info!("FileProbe open count={count} bytes={bytes} private={safe}");
                    }
                    Ok(Ok(None)) => log::info!("FileProbe open cancelled"),
                    _ => log::error!("FileProbe open failed"),
                }
            } else {
                let picker = export_document("mcbtodo-test.md".into());
                match futures::executor::block_on(picker) {
                    Ok(Some(write)) if code == 133 => {
                        use std::sync::{
                            Arc,
                            atomic::{AtomicBool, Ordering},
                        };
                        let checked = Arc::new(AtomicBool::new(false));
                        let flag = checked.clone();
                        let outcome = write(
                            "Synthetic data must not be written".into(),
                            Box::new(move || {
                                flag.store(true, Ordering::Release);
                                Err(workbench::AndroidAccess::Changed)
                            }),
                        );
                        if checked.load(Ordering::Acquire)
                            && outcome
                                == Err(workbench::AndroidExportError::Access(
                                    workbench::AndroidAccess::Changed,
                                ))
                        {
                            log::info!("FileProbe revoked after output opened");
                        } else {
                            log::error!("FileProbe missing final authorization");
                        }
                    }
                    Ok(Some(write)) if code == 135 => {
                        drop(write);
                        log::info!("FileProbe rejected before write");
                    }
                    Ok(Some(write)) => {
                        match write("# GPUI\n文档验收🙂\n".to_string(), Box::new(|| Ok(()))) {
                            Ok(_) => log::info!("FileProbe export verified"),
                            Err(_) => log::error!("FileProbe export rejected"),
                        }
                    }
                    Ok(None) => log::info!("FileProbe export cancelled"),
                    Err(_) => log::error!("FileProbe picker failed"),
                }
            }
        });
}
