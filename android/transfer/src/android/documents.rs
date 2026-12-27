use super::*;
use anyhow::Context;
use jni::objects::{JByteArray, JString};
use serde_json::Value;
use std::{
    fs,
    io::{self, Read, Write},
};

pub(super) enum Job {
    Check(Op, Option<String>),
    Selected(Flow, Object),
    Discard,
}

fn prefs(owner: &Shared, env: &mut Env) -> Result<(Option<String>, bool)> {
    let name = env.new_string("decisions")?;
    let preferences = call!(
        env,
        owner.activity.as_ref(),
        "getSharedPreferences",
        "(Ljava/lang/String;I)Landroid/content/SharedPreferences;",
        &name,
        0i32
    )
    .l()?;
    let all = call!(env, &preferences, "getAll", "()Ljava/util/Map;").l()?;
    let dir = owner
        .home
        .parent()
        .context("missing app directory")?
        .join("shared_prefs");
    let bak = dir.join("decisions.xml.bak");
    ensure!(
        matches!(bak.symlink_metadata(),Err(e) if e.kind()==io::ErrorKind::NotFound),
        "unrecovered preferences"
    );
    if call!(env, &all, "isEmpty", "()Z").z()? {
        let path = dir.join("decisions.xml");
        match path.symlink_metadata() {
            Ok(meta) => {
                ensure!(meta.is_file() && meta.len() <= 8 * 1024 * 1024);
                verify_empty_map(&fs::read_to_string(path)?)?;
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        }
    }
    let mut has = |key: &str| -> Result<bool> {
        let key = env.new_string(key)?;
        Ok(call!(env, &all, "containsKey", "(Ljava/lang/Object;)Z", &key).z()?)
    };
    let history = has("acknowledged")? || has("retired")?;
    let pending = if has("pending")? {
        let key = env.new_string("pending")?;
        let value = call!(
            env,
            &all,
            "get",
            "(Ljava/lang/Object;)Ljava/lang/Object;",
            &key
        )
        .l()?;
        ensure!(!value.is_null() && env.is_instance_of(&value, js!("java/lang/String"))?);
        Some(JString::cast_local(env, value)?.try_to_string(env)?)
    } else {
        None
    };
    Ok((pending, history))
}
fn dispatch(owner: &Shared, env: &mut Env, op: Op, token: Option<&str>) -> Result<Value> {
    let (pending, history) = if op.needs_preferences() {
        prefs(owner, env)?
    } else {
        (None, false)
    };
    let request = op.request(token, pending.as_deref(), history)?;
    let response = (owner.dispatch)(&owner.home, &request);
    Ok(serde_json::from_str(&response)?)
}
fn check(owner: &Shared, env: &mut Env, op: Op, token: Option<&str>) -> Result<Completion> {
    let action = check_reply(op, dispatch(owner, env, op, token)?, None)?;
    let imported = matches!(action, Action::Review { imported: true, .. });
    let done = Completion::from(action);
    Ok(if imported {
        done.cleanup_input(&owner.home)
    } else {
        done
    })
}
fn remove_private(path: &Path) -> Result<()> {
    match path.symlink_metadata() {
        Ok(meta) => {
            ensure!(meta.is_file());
            fs::remove_file(path)?;
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(e.into()),
    }
    Ok(())
}

pub(super) struct Stream<'e, 'local> {
    env: &'e mut Env<'local>,
    object: JObject<'local>,
    buffer: JByteArray<'local>,
}
fn unreadable(error: jni::errors::Error) -> io::Error {
    io::Error::other(error)
}
impl Read for Stream<'_, '_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let size = buf.len().min(32768);
        if size == 0 {
            return Ok(0);
        }
        let n = self
            .env
            .call_method(
                &self.object,
                js!("read"),
                sig!("([BII)I"),
                &[(&self.buffer).into(), 0i32.into(), (size as i32).into()],
            )
            .and_then(|v| v.i())
            .map_err(unreadable)?;
        if n == -1 {
            return Ok(0);
        }
        if n <= 0 || n as usize > size {
            return Err(io::Error::other("invalid provider read length"));
        }
        let n = n as usize;
        let mut bytes = [0i8; 32768];
        self.buffer
            .get_region(self.env, 0, &mut bytes[..n])
            .map_err(unreadable)?;
        for (out, b) in buf[..n].iter_mut().zip(bytes.iter()) {
            *out = *b as u8;
        }
        Ok(n)
    }
}
impl Write for Stream<'_, '_> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let n = buf.len().min(32768);
        let mut bytes = [0i8; 32768];
        for (out, b) in bytes[..n].iter_mut().zip(buf) {
            *out = *b as i8;
        }
        self.buffer
            .set_region(self.env, 0, &bytes[..n])
            .map_err(unreadable)?;
        self.env
            .call_method(
                &self.object,
                js!("write"),
                sig!("([BII)V"),
                &[(&self.buffer).into(), 0i32.into(), (n as i32).into()],
            )
            .map_err(unreadable)?;
        Ok(n)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.env
            .call_method(&self.object, js!("flush"), sig!("()V"), &[])
            .map_err(unreadable)?;
        Ok(())
    }
}

pub(super) fn stream<T>(
    owner: &Shared,
    env: &mut Env,
    uri: &Object,
    write: bool,
    f: impl FnOnce(&mut Stream<'_, '_>) -> Result<T>,
) -> Result<T> {
    let resolver = call!(
        env,
        owner.activity.as_ref(),
        "getContentResolver",
        "()Landroid/content/ContentResolver;"
    )
    .l()?;
    let uri = uri.as_ref();
    let scheme = call!(env, uri, "getScheme", "()Ljava/lang/String;").l()?;
    ensure!(
        !scheme.is_null() && JString::cast_local(env, scheme)?.try_to_string(env)? == "content"
    );
    let buffer = env.new_byte_array(32768)?;
    let object = if write {
        let mode = env.new_string("wt")?;
        call!(
            env,
            &resolver,
            "openOutputStream",
            "(Landroid/net/Uri;Ljava/lang/String;)Ljava/io/OutputStream;",
            uri,
            &mode
        )
        .l()?
    } else {
        call!(
            env,
            &resolver,
            "openInputStream",
            "(Landroid/net/Uri;)Ljava/io/InputStream;",
            uri
        )
        .l()?
    };
    ensure!(!object.is_null());
    let mut file = Stream {
        env,
        object,
        buffer,
    };
    let outcome = f(&mut file);
    if outcome.is_err() {
        file.env.exception_clear();
    }
    let close = file
        .env
        .call_method(&file.object, js!("close"), sig!("()V"), &[]);
    let value = outcome?;
    close?;
    Ok(value)
}

struct Destination<'a, 'local> {
    owner: &'a Shared,
    env: &'a mut Env<'local>,
    uri: &'a Object,
}
impl Document for Destination<'_, '_> {
    fn read<T>(&mut self, f: impl FnOnce(&mut dyn Read) -> Result<T>) -> Result<T> {
        stream(self.owner, self.env, self.uri, false, |r| f(r))
    }
    fn write<T>(&mut self, f: impl FnOnce(&mut dyn Write) -> Result<T>) -> Result<T> {
        stream(self.owner, self.env, self.uri, true, |w| f(w))
    }
}
pub(super) fn execute(owner: &Shared, env: &mut Env, job: Job) -> Result<Completion> {
    match job {
        Job::Check(op, token) => check(owner, env, op, token.as_deref()),
        Job::Discard => {
            remove_private(&owner.home.join(INPUT))?;
            check(owner, env, Op::Prepare, None)
        }
        Job::Selected(Flow::Gate, uri) => {
            let prepared = check(owner, env, Op::Prepare, None)?;
            if prepared.action != Action::Choose {
                return Ok(prepared);
            }
            let digest = stage(
                &owner.home,
                &mut Destination {
                    owner,
                    env,
                    uri: &uri,
                },
            )?;
            let result = dispatch(owner, env, Op::Import, None)
                .and_then(|reply| check_reply(Op::Import, reply, Some(&digest)))
                .unwrap_or_else(|_| {
                    env.exception_clear();
                    Action::Failed(Problem::Local)
                });
            Ok(Completion::from(result).cleanup_input(&owner.home))
        }
        Job::Selected(flow, uri) => {
            let op = if flow == Flow::Lab {
                Op::Lab
            } else {
                Op::Backup
            };
            let reply = dispatch(owner, env, op, None)?;
            let done = export_archive(
                &owner.home,
                flow,
                reply,
                &mut Destination {
                    owner,
                    env,
                    uri: &uri,
                },
            );
            // Provider failures are now values, not errors escaping managed().
            if matches!(done.action, Action::Failed(_)) {
                env.exception_clear();
            }
            Ok(done)
        }
    }
}

/// A selected URI can be consumed once, only by the original foreground
/// Activity. Nothing is written if the caller drops it after revalidation.
pub type WriteDocument = Box<
    dyn FnOnce(String, Box<dyn FnOnce() -> Result<(), Access> + Send>) -> Result<String, FileIssue>
        + Send,
>;
pub(super) type Selected = Box<dyn FnOnce(Result<Option<WriteDocument>>) + Send>;

pub fn choose_document(name: String, selected: Selected) {
    match current() {
        Some(owner) => owner.post(Event::ChooseDocument(name, selected)),
        None => selected(Err(anyhow::anyhow!("系统文件选择器尚未就绪"))),
    }
}

pub(super) fn writer(owner: &Arc<Shared>, uri: Object) -> WriteDocument {
    let weak = Arc::downgrade(owner);
    Box::new(move |text, authorized| {
        let _guard = IO.lock().unwrap_or_else(|e| e.into_inner());
        let session = weak
            .upgrade()
            .filter(|a| a.current() && a.resumed.load(Ordering::Acquire))
            .ok_or(FileIssue::Access(Access::Changed))?;
        managed_transfer(Err(FileIssue::Unreadable), |env| {
            let result = export_text(
                &mut Destination {
                    owner: &session,
                    env,
                    uri: &uri,
                },
                &text,
                || session.current() && session.resumed.load(Ordering::Acquire),
                authorized,
            );
            if result.is_err() {
                env.exception_clear();
            }
            Ok(result.map_err(|error| error.issue))
        })
    })
}
