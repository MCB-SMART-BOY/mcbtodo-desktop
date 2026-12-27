//! Android file prompts complete asynchronously through the same registered
//! ActivityResult callback as workspace transfer, with a separate request id.
use anyhow::{anyhow, Result};
use futures::channel::oneshot;
use gpui::PathPromptOptions;
use std::{path::PathBuf, sync::OnceLock};

type Selection = Result<Option<Vec<PathBuf>>>;
type Picker = fn(bool, Box<dyn FnOnce(Selection) + Send>);
static PICKER: OnceLock<Picker> = OnceLock::new();

pub fn install(pick: Picker) {
    PICKER.get_or_init(|| pick);
}

pub fn prompt(options: PathPromptOptions) -> oneshot::Receiver<Selection> {
    let (send, receive) = oneshot::channel();
    if !options.files || options.directories {
        let _ = send.send(Err(anyhow!("Android 文件选择器不返回目录路径")));
    } else if let Some(pick) = PICKER.get() {
        pick(
            options.multiple,
            Box::new(move |result| {
                let _ = send.send(result);
            }),
        );
    } else {
        let _ = send.send(Err(anyhow!("系统文件选择器尚未就绪")));
    }
    receive
}
