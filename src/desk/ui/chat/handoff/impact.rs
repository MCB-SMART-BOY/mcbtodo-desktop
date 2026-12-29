//! The same work dependencies as mcbharness board impact. These chips
//! navigate in the current Desk. They are never part of the exported brief.
use super::*;

#[derive(Debug, PartialEq, Eq, PartialOrd, Ord, Clone, Copy)]
pub(super) enum Gate {
    Ready,
    Last,
    More,
    Paused,
}
impl Gate {
    pub(super) fn from_row(id: Id, row: &Row) -> Self {
        match (
            row.blocked_by.as_slice(),
            row.outside_blockers.unwrap_or_default(),
        ) {
            ([only], 0) if *only == id => Self::Last,
            ([], 0) if row.ready => Self::Ready,
            ([], 0) => Self::Paused,
            _ => Self::More,
        }
    }
    // The impact bucket describes prerequisites, not permission to start another run.
    pub(super) fn presentation(self, row: &Row) -> (&'static str, bool) {
        match self {
            Self::Ready => match Stage::observe(row) {
                Stage::Ready => ("可开始", true),
                Stage::Unassigned => ("未设执行者", false),
                Stage::Running => ("执行中", false),
                Stage::Review if receipt_only(row) => ("仅收件，未共享成果", false),
                Stage::Review => ("待复核", false),
                Stage::AwaitCompletion => ("待确认完成", false),
                stage => (stage.label(receipt_only(row)), false),
            },
            Self::Last => ("只等这项", false),
            Self::More => ("仍有前置", false),
            Self::Paused => ("暂缓", false),
        }
    }
}
pub(super) fn following<'a>(desk: &'a Desk, source: &Row) -> Vec<(Gate, &'a Row)> {
    if source.dependents.is_empty() || source.item.home != desk.scope {
        return vec![];
    }
    let ids = source.dependents.iter().copied().collect::<HashSet<_>>();
    let mut rows: Vec<_> = desk
        .view
        .rows
        .iter()
        .filter(|r| {
            ids.contains(&r.item.id)
                && r.item.home == desk.scope
                && !r.item.inbox
                && r.requires.contains(&source.item.id)
                && Stage::observe(r) != Stage::Closed
        })
        .map(|r| (Gate::from_row(source.item.id, r), r))
        .collect();
    rows.sort_by_key(|(gate, row)| (*gate, row.item.due.is_none(), row.item.due, row.item.id));
    rows
}

impl Workbench {
    pub(super) fn followup_work(&self, source: &Row, cx: &mut Context<Self>) -> Option<Div> {
        let desk = &self.shown;
        let rows = following(desk, source);
        if rows.is_empty() {
            return None;
        }
        let count = rows.len();
        let mut group = column().flex_none().gap_1().mt_1().child(
            row()
                .flex_none()
                .child(section("后续安排"))
                .child(caption(format!("{count} 项"))),
        );
        if Stage::observe(source) == Stage::AwaitCompletion
            && rows.iter().any(|x| x.0 == Gate::Last)
        {
            group =
                group.child(caption("复核已通过，确认完成后再看后续安排。").whitespace_normal());
        }
        for (gate, row) in rows.into_iter().take(4) {
            let work = &row.item;
            let seen = Observation::capture(desk);
            let from = source.item.id;
            let rev = work.rev;
            let id = work.id;
            let slot = work.blocks().min_by_key(|b| b.start);
            let when = slot
                .map(|b| {
                    let other = work.extra_blocks.len();
                    let suffix = if other > 0 {
                        format!(" 等 {} 段", other + 1)
                    } else {
                        String::new()
                    };
                    format!(
                        "{}{}",
                        b.start.with_timezone(&desk.zone).format("%m/%d %H:%M"),
                        suffix
                    )
                })
                .unwrap_or_else(|| {
                    work.due.map_or_else(
                        || "未排期".into(),
                        |due| format!("{} 截止", due.format("%m/%d")),
                    )
                });
            let (label, available) = gate.presentation(row);
            let color = if available {
                colors().positive
            } else {
                colors().muted
            };
            group = group.child(
                control(format!("follow-work-{id}"))
                    .w_full()
                    .h(px(50.))
                    .px_1()
                    .gap_1()
                    .child(
                        column()
                            .flex_1()
                            .min_w_0()
                            .gap(px(2.))
                            .child(div().truncate().child(crate::reading::inline(&work.title)))
                            .child(
                                caption(format!("{label} · {when}"))
                                    .truncate()
                                    .text_color(rgb(color)),
                            ),
                    )
                    .child(icon(
                        if slot.is_some() {
                            Icon::Calendar
                        } else {
                            Icon::Right
                        },
                        colors().muted,
                    ))
                    .on_click(cx.listener(move |app, _, window, cx| {
                        if app.page != Page::Chat
                            || app.shown.focus != Some(from)
                            || !seen.is_current(&app.shown)
                            || app.preview_brief().is_none()
                            || !app.shown.view.rows.iter().any(|r| {
                                r.item.id == id && r.item.rev == rev && r.requires.contains(&from)
                            })
                        {
                            return;
                        }
                        app.dismiss_chat_controls(window, cx);
                        app.locate_work(id, slot, window, cx);
                    })),
            );
        }
        if count > 4 {
            group = group.child(caption(format!("另 {} 项可在关系图查看", count - 4)));
        }
        Some(group)
    }
}
