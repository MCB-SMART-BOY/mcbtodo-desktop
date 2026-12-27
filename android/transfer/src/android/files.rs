//! Ordinary GPUI file selection. No archive handler, persisted URI permission
//! or filesystem path inference. Materialize the user's chosen documents on a
//! worker while the Activity's temporary read grant is valid.
use super::*;
use jni::objects::JString;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};

type Selection = Option<Vec<PathBuf>>;
pub(super) type Reply = Box<dyn FnOnce(Result<Selection>) + Send>;

pub fn pick_files(multiple: bool, reply: Reply) {
    match current() {
        Some(owner) => owner.post(Event::PickFiles(multiple, reply)),
        None => reply(Err(anyhow::anyhow!("工作台尚未连接系统文件选择器"))),
    }
}

pub(super) fn selection(env: &mut Env, data: &JObject) -> jni::errors::Result<Vec<Object>> {
    let clip = call!(env, data, "getClipData", "()Landroid/content/ClipData;").l()?;
    let mut uris = vec![];
    if clip.is_null() {
        let uri = call!(env, data, "getData", "()Landroid/net/Uri;").l()?;
        if !uri.is_null() {
            uris.push(env.new_global_ref(uri)?);
        }
    } else {
        let n = call!(env, &clip, "getItemCount", "()I").i()?;
        for index in 0..n {
            let uri = env.with_local_frame(6, |env| -> jni::errors::Result<Option<Object>> {
                let item = call!(
                    env,
                    &clip,
                    "getItemAt",
                    "(I)Landroid/content/ClipData$Item;",
                    index
                )
                .l()?;
                let uri = call!(env, &item, "getUri", "()Landroid/net/Uri;").l()?;
                if uri.is_null() {
                    Ok(None)
                } else {
                    Ok(Some(env.new_global_ref(uri)?))
                }
            })?;
            uris.push(uri.ok_or(jni::errors::Error::NullPtr("missing document uri"))?);
        }
    }
    if uris.is_empty() {
        return Err(jni::errors::Error::NullPtr("empty file selection"));
    }
    Ok(uris)
}

fn display_name(owner: &Shared, env: &mut Env, uri: &JObject) -> Result<String> {
    let resolver = call!(
        env,
        owner.activity.as_ref(),
        "getContentResolver",
        "()Landroid/content/ContentResolver;"
    )
    .l()?;
    let column = env.new_string("_display_name")?;
    let projection = env.new_object_array(1, js!("java/lang/String"), &column)?;
    let null = JObject::null();
    let cursor=call!(env,&resolver,"query","(Landroid/net/Uri;[Ljava/lang/String;Ljava/lang/String;[Ljava/lang/String;Ljava/lang/String;)Landroid/database/Cursor;",uri,&projection,&null,&null,&null).l()?;
    if !cursor.is_null() {
        let name = (|| -> Result<Option<String>> {
            if call!(env, &cursor, "moveToFirst", "()Z").z()? {
                let name = call!(env, &cursor, "getString", "(I)Ljava/lang/String;", 0i32).l()?;
                if !name.is_null() {
                    return Ok(Some(JString::cast_local(env, name)?.try_to_string(env)?));
                }
            }
            Ok(None)
        })();
        if name.is_err() {
            env.exception_clear();
        }
        call!(env, &cursor, "close", "()V");
        if let Some(name) = name?.filter(|s| !s.is_empty()) {
            return Ok(name);
        }
    }
    let last = call!(env, uri, "getLastPathSegment", "()Ljava/lang/String;").l()?;
    if last.is_null() {
        Ok(String::new())
    } else {
        Ok(JString::cast_local(env, last)?.try_to_string(env)?)
    }
}

fn materialize(owner: &Arc<Shared>, env: &mut Env, uris: Vec<Object>) -> Result<Selection> {
    if uris.is_empty() {
        return Ok(None);
    }
    let cache = call!(
        env,
        owner.activity.as_ref(),
        "getCacheDir",
        "()Ljava/io/File;"
    )
    .l()?;
    let path = call!(env, &cache, "getAbsolutePath", "()Ljava/lang/String;").l()?;
    let root = PathBuf::from(JString::cast_local(env, path)?.try_to_string(env)?).canonicalize()?;
    let mut staged = vec![];
    let mut remaining = LIMIT;
    for uri in uris {
        ensure!(owner.current());
        let item = env.with_local_frame(32, |env| -> Result<_> {
            let scheme = call!(env, uri.as_ref(), "getScheme", "()Ljava/lang/String;").l()?;
            ensure!(
                !scheme.is_null()
                    && JString::cast_local(env, scheme)?.try_to_string(env)? == "content"
            );
            let name = attachment_name(&display_name(owner, env, uri.as_ref())?);
            let dir = tempfile::Builder::new()
                .permissions(std::fs::Permissions::from_mode(0o700))
                .prefix("gpui-import-")
                .tempdir_in(&root)?;
            let path = dir.path().join(name);
            let mut file = std::fs::OpenOptions::new()
                .create_new(true)
                .write(true)
                .mode(0o600)
                .open(&path)?;
            documents::stream(owner, env, &uri, false, |r| {
                copy_attachment(r, &mut file, &mut remaining)?;
                Ok(())
            })?;
            file.sync_all()?;
            Ok((dir, path))
        })?;
        staged.push(item);
    }
    ensure!(owner.current());
    // The caller gets all files or none. Before this point every failure
    // removes all partially materialized imports via TempDir::drop.
    Ok(Some(
        staged
            .into_iter()
            .map(|(dir, path)| {
                let _ = dir.keep();
                path
            })
            .collect(),
    ))
}

pub(super) fn deliver(owner: Arc<Shared>, uris: Vec<Object>, reply: Reply) {
    let _ = std::thread::Builder::new()
        .name("gpui-file-import".into())
        .spawn(move || {
            let result = managed(|env| materialize(&owner, env, uris))
                .map_err(|_| anyhow::anyhow!("无法读取所选文件，请重新选择"));
            reply(result);
        });
}
