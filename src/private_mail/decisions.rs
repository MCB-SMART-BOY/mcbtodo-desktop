use super::*;
use anyhow::bail;

impl Store {
    fn preflight(&self, desk: &mut Desk, seen: &Entry, excerpt: &str) -> Result<()> {
        ensure!(
            Owner::from_desk(desk) == self.owner,
            "账号或范围已切换，请重开私人摘录"
        );
        seen.message.verify(excerpt)?;
        let observed = desk.view.cursor.clone();
        desk.refresh()?;
        ensure!(
            Owner::from_desk(desk) == self.owner && desk.view.cursor == observed,
            "工作区已变化，请核对当前目标后重试"
        );
        Ok(())
    }

    /// A personal reference never advances a workspace cursor.
    pub fn link(&self, desk: &mut Desk, seen: &Entry, excerpt: &str, work: Id) -> Result<()> {
        self.preflight(desk, seen, excerpt)?;
        // The board omits inbox items. An owner's inventory may contain the
        // whole root, so filter it again to direct membership in this scope.
        let inventory = desk.environment()?;
        ensure!(
            inventory.items.iter().any(|item| item.id == work
                && (item.home == desk.scope
                    || (desk.is_owner()
                        && inventory
                            .members
                            .iter()
                            .any(|m| m.scope == desk.scope && m.item == work)))),
            "目标工作已移出当前范围或不可见"
        );
        self.update(|data| {
            let row = data.current(seen)?;
            ensure!(
                !row.decisions.iter().any(|d| d.work == work
                    && d.revision == row.message.revision
                    && d.excerpt == excerpt
                    && d.state != Delivery::Rejected),
                "已关联这段原文"
            );
            row.decisions.push(Decision {
                revision: row.message.revision,
                excerpt: excerpt.into(),
                scope: desk.scope,
                work,
                state: Delivery::Linked,
                request: None,
            });
            Ok(())
        })
    }

    pub fn unlink(&self, seen: &Entry, decision: &Decision) -> Result<()> {
        ensure!(
            decision.state == Delivery::Linked,
            "只能移除私人关联，收件回执需保留"
        );
        self.update(|data| {
            let row = data.current(seen)?;
            ensure!(row.decisions.contains(decision), "未找到对应的私人关联");
            row.decisions.retain(|d| d != decision);
            Ok(())
        })
    }

    pub(super) fn reserve(
        &self,
        seen: &Entry,
        excerpt: &str,
        work: Id,
        token: Pending,
    ) -> Result<()> {
        self.update(|data| {
            let row = data.current(seen)?;
            ensure!(
                !row.decisions.iter().any(|d| d.state == Delivery::Pending),
                "前一项收件结果尚未确认，请核对原回执，勿重复提交"
            );
            ensure!(
                !row.decisions
                    .iter()
                    .any(|d| d.state == Delivery::Shared && d.revision == row.message.revision),
                "此版摘录已记入工作收件，请先核对原工作"
            );
            row.decisions.push(Decision {
                revision: row.message.revision,
                excerpt: excerpt.into(),
                scope: self.owner.scope,
                work,
                state: Delivery::Pending,
                request: Some(token.to_string()),
            });
            Ok(())
        })
    }

    /// Claim the exact revision before submitting. The SDK sees only the
    /// independently reviewed work title. A second window, including a
    /// restarted one, may read the receipt but cannot claim it again.
    pub fn capture(&self, desk: &mut Desk, seen: &Entry, excerpt: &str, title: &str) -> Result<()> {
        self.preflight(desk, seen, excerpt)?;
        let mut claimed = None;
        let result = desk.capture_inbox_checked(
            desk.scope,
            &desk.view.cursor.clone(),
            title,
            |work, token| {
                self.reserve(seen, excerpt, work, token)?;
                claimed = Some((work, token));
                Ok(())
            },
        );
        // SDK errors after a reservation indicate local failure or definite
        // refusal. An ambiguous dispatch is Ok with a pending write.
        if let Err(error) = result {
            if let Some((_, token)) = claimed {
                self.settle(seen.id, token, Delivery::Rejected)?;
            }
            return Err(error);
        }
        let (work, token) = claimed.context("未能记录原请求，请核对收件箱")?;
        if desk.pending_write() == Some(token) {
            bail!("收件结果未知，请核对原回执，勿重复提交");
        }
        self.confirm(desk, seen.id, work, token)
    }

    /// No request body or submit operation is available during recovery.
    pub fn reconcile(&self, desk: &mut Desk, seen: &Entry) -> Result<()> {
        ensure!(
            Owner::from_desk(desk) == self.owner,
            "请回到原工作区、账号和范围核对"
        );
        let mut data = self.read()?;
        let row = data.current(seen)?;
        let d = row
            .decisions
            .iter()
            .find(|d| d.state == Delivery::Pending)
            .context("没有待核对的工作收件")?;
        let token = d.request.as_deref().context("缺少原核对标识")?.parse()?;
        self.confirm(desk, seen.id, d.work, token)
    }

    fn confirm(&self, desk: &Desk, entry: Id, work: Id, token: Pending) -> Result<()> {
        desk.reconcile_inbox(&token, work)
            .context("尚未查到匹配回执，请用原会话核对，勿重复提交")?;
        self.settle(entry, token, Delivery::Shared)
            .context("收件已保存，私人关联待核对，请勿重新提交")
    }

    // A correction, draft edit or status change may have arrived after the
    // claim. Settle only that exact attempt, leaving the newer text alone.
    fn settle(&self, entry: Id, token: Pending, state: Delivery) -> Result<()> {
        let request = token.to_string();
        self.update(|data| {
            let d = data
                .entries
                .iter_mut()
                .find(|e| e.id == entry)
                .and_then(|e| {
                    e.decisions
                        .iter_mut()
                        .find(|d| d.request.as_ref() == Some(&request))
                })
                .context("缺少原收件记录，请勿重新提交")?;
            ensure!(
                d.state == Delivery::Pending || d.state == state,
                "收件记录不一致，请手动核对"
            );
            d.state = state;
            Ok(())
        })
    }
}
