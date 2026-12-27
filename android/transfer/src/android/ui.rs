use super::*;
mod startup;
pub(super) use startup::{Startup, check_closed, show_startup, startup_click, toast};

#[derive(Default)]
pub(super) struct Dialog {
    window: Option<Object>,
    pub(super) buttons: Vec<(Object, Action)>,
}

pub(super) fn dismiss(owner: &Shared, env: &mut Env) -> Result<()> {
    let old = std::mem::take(&mut *owner.ui.lock().unwrap());
    if let Some(window) = old.window {
        call!(env, window.as_ref(), "dismiss", "()V");
    }
    Ok(())
}

pub(super) fn show(owner: &Shared, env: &mut Env, screen: Panel) -> Result<()> {
    dismiss(owner, env)?;
    let labels = screen
        .actions
        .iter()
        .map(|(text, _)| *text)
        .collect::<Vec<_>>();
    let (window, buttons) = render(
        owner.activity.as_ref(),
        env,
        screen.title,
        &screen.message,
        &labels,
        true,
    )?;
    *owner.ui.lock().unwrap() = Dialog {
        window: Some(window),
        buttons: buttons
            .into_iter()
            .zip(screen.actions.into_iter().map(|(_, action)| action))
            .collect(),
    };
    Ok(())
}

fn render(
    activity: &JObject,
    env: &mut Env,
    title: &str,
    message: &str,
    labels: &[&str],
    bind: bool,
) -> Result<(Object, Vec<Object>)> {
    let builder = env.new_object(
        js!("android/app/AlertDialog$Builder"),
        sig!("(Landroid/content/Context;)V"),
        &[activity.into()],
    )?;
    let title = env.new_string(title)?;
    let message = env.new_string(message)?;
    call!(
        env,
        &builder,
        "setTitle",
        "(Ljava/lang/CharSequence;)Landroid/app/AlertDialog$Builder;",
        &title
    );
    call!(
        env,
        &builder,
        "setMessage",
        "(Ljava/lang/CharSequence;)Landroid/app/AlertDialog$Builder;",
        &message
    );
    call!(
        env,
        &builder,
        "setCancelable",
        "(Z)Landroid/app/AlertDialog$Builder;",
        false
    );
    let d = call!(env, &builder, "create", "()Landroid/app/AlertDialog;").l()?;
    let window = call!(env, &d, "getWindow", "()Landroid/view/Window;").l()?;
    call!(env, &window, "addFlags", "(I)V", 0x2000i32);
    let keys = [-1, -2, -3];
    for (key, text) in keys.iter().zip(labels) {
        let label = env.new_string(text)?;
        call!(
            env,
            &d,
            "setButton",
            "(ILjava/lang/CharSequence;Landroid/content/DialogInterface$OnClickListener;)V",
            *key,
            &label,
            &JObject::null()
        );
    }
    call!(env, &d, "show", "()V");
    let mut buttons = vec![];
    if bind {
        for key in keys.into_iter().take(labels.len()) {
            let button = call!(env, &d, "getButton", "(I)Landroid/widget/Button;", key).l()?;
            call!(
                env,
                &button,
                "setOnClickListener",
                "(Landroid/view/View$OnClickListener;)V",
                activity
            );
            buttons.push(env.new_global_ref(&button)?);
        }
    }
    let id = env
        .get_static_field(js!("android/R$id"), js!("message"), sig!("I"))?
        .i()?;
    let view = call!(env, &d, "findViewById", "(I)Landroid/view/View;", id).l()?;
    if !view.is_null() && env.is_instance_of(&view, js!("android/widget/TextView"))? {
        call!(env, &view, "setTextIsSelectable", "(Z)V", true);
    }
    Ok((env.new_global_ref(&d)?, buttons))
}

pub(super) fn pick(
    owner: &Shared,
    env: &mut Env,
    code: i32,
    multiple: bool,
    document: Option<&str>,
) -> Result<()> {
    let import = matches!(code, IMPORT | FILES);
    let action = env.new_string(if import {
        "android.intent.action.OPEN_DOCUMENT"
    } else {
        "android.intent.action.CREATE_DOCUMENT"
    })?;
    let intent = env.new_object(
        js!("android/content/Intent"),
        sig!("(Ljava/lang/String;)V"),
        &[(&action).into()],
    )?;
    let category = env.new_string("android.intent.category.OPENABLE")?;
    let mime = env.new_string(if import {
        "*/*"
    } else if let Some(name) = document {
        if name.ends_with(".md") {
            "text/markdown"
        } else {
            "text/plain"
        }
    } else {
        "application/x-tar"
    })?;
    call!(
        env,
        &intent,
        "addCategory",
        "(Ljava/lang/String;)Landroid/content/Intent;",
        &category
    );
    call!(
        env,
        &intent,
        "setType",
        "(Ljava/lang/String;)Landroid/content/Intent;",
        &mime
    );
    if import {
        call!(
            env,
            &intent,
            "addFlags",
            "(I)Landroid/content/Intent;",
            1i32
        );
        let key = env.new_string("android.intent.extra.ALLOW_MULTIPLE")?;
        call!(
            env,
            &intent,
            "putExtra",
            "(Ljava/lang/String;Z)Landroid/content/Intent;",
            &key,
            multiple
        );
    } else {
        let key = env.new_string("android.intent.extra.TITLE")?;
        let name = env.new_string(if let Some(name) = document {
            name
        } else if code == LAB {
            "mcbtodo-lab.tar"
        } else {
            "mcbtodo-backup.tar"
        })?;
        call!(
            env,
            &intent,
            "putExtra",
            "(Ljava/lang/String;Ljava/lang/String;)Landroid/content/Intent;",
            &key,
            &name
        );
    }
    call!(
        env,
        owner.activity.as_ref(),
        "startActivityForResult",
        "(Landroid/content/Intent;I)V",
        &intent,
        code
    );
    Ok(())
}
