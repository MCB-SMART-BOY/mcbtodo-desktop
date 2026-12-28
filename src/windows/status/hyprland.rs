//! Hyprland ignores xdg_toplevel.set_minimized. Park only our own ordinary
//! windows, without installing any rule, spawning a shell or reading titles.
//! The selector, origin check and move run together on the compositor thread.
use crate::tray::Event;
use mcbtodo_client::model::Id;
use std::{
    env,
    io::{self, Read, Write},
    os::unix::net::UnixStream,
    path::{Path, PathBuf},
    time::Duration,
};

#[derive(Clone)]
pub(super) struct Parking {
    socket: PathBuf,
    token: Id,
}

fn endpoint(runtime: &Path, instance: &str) -> Option<PathBuf> {
    (runtime.is_absolute()
        && !instance.is_empty()
        && instance
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-'))
    .then(|| runtime.join("hypr").join(instance).join(".socket.sock"))
}

impl Parking {
    pub(super) fn current(compositor: &str) -> Option<Self> {
        if compositor != "Wayland" {
            return None;
        }
        let runtime = env::var_os("XDG_RUNTIME_DIR")?;
        let instance = env::var("HYPRLAND_INSTANCE_SIGNATURE").ok()?;
        Some(Self {
            socket: endpoint(Path::new(&runtime), &instance)?,
            token: Id::new_v4(),
        })
    }

    fn dispatch(&self, event: Event) -> io::Result<()> {
        // Only a process id, a random hexadecimal nonce and booleans are
        // interpolated. Never interpolate a workspace name or environment.
        let command = format!(
            r#"/dispatch function()
for _,w in ipairs(hl.get_windows({{class='mcbtodo',mapped=true}})) do
  if w.pid=={pid} and w.class=='mcbtodo' and w.initial_class=='mcbtodo'
     and not w.group and not w.pinned and w.stable_id and w.workspace then
    local ws=w.workspace
    local prefix='special:mcbtodo{nonce}_'..w.stable_id..'_'
    if {hide} then
      if not ws.special and ws.id>0 and ws.name==tostring(ws.id)
         and not w.hidden and not w.swallowing and w.fullscreen==0 then
        hl.dispatch(hl.dsp.window.move({{window=w,workspace=prefix..ws.id,follow=false}}))
      end
    elseif ws.special then
      local id=ws.name:match('^'..prefix..'(%d+)$')
      if id then
        hl.dispatch(hl.dsp.window.move({{window=w,workspace=tonumber(id),follow=false}}))
        if {focus} then hl.dispatch(hl.dsp.focus({{window=w}})) end
      end
    elseif {show} and ws.id>0 and ws.name==tostring(ws.id) and not w.hidden then
      hl.dispatch(hl.dsp.focus({{window=w}}))
    end
  end
end
end"#,
            pid = std::process::id(),
            nonce = self.token.simple(),
            hide = event == Event::Hide,
            show = event == Event::Show,
            focus = matches!(event, Event::Show | Event::Quit),
        );
        let mut stream = UnixStream::connect(&self.socket)?;
        let timeout = Some(Duration::from_millis(300));
        stream.set_write_timeout(timeout)?;
        stream.set_read_timeout(timeout)?;
        stream.write_all(command.replace('\n', " ").as_bytes())?;
        let mut reply = [0; 2];
        stream.read_exact(&mut reply)?;
        if &reply != b"ok" {
            return Err(io::Error::other("Hyprland refused the window move"));
        }
        Ok(())
    }

    pub(super) fn apply(&self, event: Event) {
        // A lost reply may mean that the move did happen. Never retry a hide.
        let restore = match event {
            Event::Hide if self.dispatch(event).is_ok() => return,
            Event::Hide => Event::Available(false),
            other => other,
        };
        for delay in [0, 100, 500] {
            std::thread::sleep(Duration::from_millis(delay));
            if self.dispatch(restore).is_ok() {
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_only_a_single_instance_name_under_the_runtime_directory() {
        let root = Path::new("/run/user/1000");
        assert_eq!(
            endpoint(root, "abc_2_3-4"),
            Some(root.join("hypr/abc_2_3-4/.socket.sock"))
        );
        for name in ["", "..", "/tmp", "../other", "x\ny", "a/b"] {
            assert_eq!(endpoint(root, name), None);
        }
        assert_eq!(endpoint(Path::new("."), "abc"), None);
    }
}
