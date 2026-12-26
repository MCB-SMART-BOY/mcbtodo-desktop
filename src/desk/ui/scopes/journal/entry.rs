//! One ordinary, independently revisioned Markdown resource per daily entry.
//! UUIDv8 layout (big endian): 2-byte nonce, 3-byte civil day, 5-byte
//! namespace tag (including version and variant), 6-byte creation time in ms.
//! The tag is a classifier only. Inventory visibility, media, exact revision,
//! edit authority and the original workspace cursor remain mandatory.
use super::*;
use anyhow::{Result, ensure};
use chrono::DateTime;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::desk::ui::scopes) struct Entry {
    pub(super) period: Period,
    pub(in crate::desk::ui::scopes) id: Id,
    pub(in crate::desk::ui::scopes) revision: Option<Id>,
    pub(super) created: DateTime<Utc>,
}

fn address(scope: Id, period: Period, at: i64, nonce: [u8; 2]) -> Id {
    let mut bytes = [0u8; 16];
    bytes[..2].copy_from_slice(&nonce);
    bytes[2..5].copy_from_slice(&period.start.num_days_from_ce().to_be_bytes()[1..]);
    bytes[10..].copy_from_slice(&at.to_be_bytes()[2..]);
    let tag = Id::new_v5(&period.id(scope, Sheet::Note), &bytes);
    bytes[5..10].copy_from_slice(&tag.as_bytes()[..5]);
    bytes[6] = 0x80 | (bytes[6] & 0x0f);
    bytes[8] = 0x80 | (bytes[8] & 0x3f);
    Id::from_bytes(bytes)
}

impl Entry {
    pub(super) fn new(scope: Id, period: Period, env: &Environment) -> Option<Self> {
        let now = Utc::now().timestamp_millis();
        let mut nonce = Id::new_v4().as_u128() as u16;
        for _ in 0..=u16::MAX {
            let id = address(scope, period, now, nonce.to_be_bytes());
            if !env.resources.iter().any(|doc| doc.id == id) {
                let entry = Self::decode(scope, id, None)?;
                return (entry.period == period).then_some(entry);
            }
            nonce = nonce.wrapping_add(1);
        }
        None
    }

    fn decode(scope: Id, id: Id, revision: Option<Id>) -> Option<Self> {
        let b = id.as_bytes();
        if b[6] >> 4 != 8 {
            return None;
        }
        let day = i32::from_be_bytes([0, b[2], b[3], b[4]]);
        let period = Period::new(Scale::Day, NaiveDate::from_num_days_from_ce_opt(day)?).ok()?;
        let mut ms = [0; 8];
        ms[2..].copy_from_slice(&b[10..]);
        let at = i64::from_be_bytes(ms);
        if address(scope, period, at, [b[0], b[1]]) != id {
            return None;
        }
        Some(Self {
            period,
            id,
            revision,
            created: DateTime::from_timestamp_millis(at)?,
        })
    }

    pub(super) fn visible(env: &Environment, scope: Id) -> Vec<Self> {
        if !env.scopes.iter().any(|s| s.id == scope) {
            return Vec::new();
        }
        let mut entries: Vec<_> = env
            .resources
            .iter()
            .filter(|doc| doc.home == scope && doc.media == "text/markdown")
            .filter_map(|doc| Self::decode(scope, doc.id, Some(doc.revision)))
            .collect();
        entries.sort_by_key(|e| std::cmp::Reverse((e.created, e.id)));
        entries
    }

    pub(in crate::desk::ui::scopes) fn put(
        self,
        env: &Environment,
        scope: Id,
        text: String,
    ) -> Result<ResourceEdit> {
        ensure!(
            env.editable && env.scopes.iter().any(|s| s.id == scope),
            "当前范围不可编辑。"
        );
        ensure!(
            Self::decode(scope, self.id, self.revision) == Some(self),
            "手账归属已变化，请先保留草稿。"
        );
        let current = env.resources.iter().find(|doc| doc.id == self.id);
        ensure!(
            match (current, self.revision) {
                (None, None) => true,
                (Some(doc), Some(rev)) =>
                    doc.home == scope && doc.media == "text/markdown" && doc.revision == rev,
                _ => false,
            },
            "这篇记录已变化，请保留草稿并重新核对。"
        );
        ensure!(!text.trim().is_empty(), "请先写下内容。");
        Ok(ResourceEdit::Revise {
            expected_revision: self.revision,
            id: self.id,
            home: scope,
            media: "text/markdown".into(),
            text,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_visible_exact_markdown_revision_can_be_edited() {
        let scope = Id::new_v4();
        let day = Period::new(Scale::Day, "2026-12-21".parse().unwrap()).unwrap();
        let id = address(scope, day, 1_798_000_000_999, [2, 3]);
        let revision = Id::new_v4();
        let mut env: Environment = serde_json::from_value(serde_json::json!({
            "cursor":{"root":scope,"epoch":Id::new_v4(),"seq":1,"digest":"original"},
            "date":day.start,
            "scopes":[{"id":scope,"home":null,"rev":1,"name":"笔记","project":null}],
            "resources":[{"home":scope,"id":id,"media":"text/markdown","rev":1,
                "revision":revision,"hash":"content","len":10}],
            "items":[],"labels":{},"members":[],"relations":[],"today":[],"editable":true
        }))
        .unwrap();
        let body = "# 同名\n\n---\n\n<!-- copied -->\n";
        let entry = Entry::visible(&env, scope)[0];
        assert!(matches!(entry.put(&env,scope,body.into()).unwrap(),
            ResourceEdit::Revise {id:written, text, ..} if written==id && text==body));
        let fresh = Entry::new(scope, day, &env).unwrap();
        assert_ne!(fresh.id, id);
        assert!(fresh.put(&env, scope, body.into()).is_ok());
        // An overlapping creation never silently becomes an update.
        let collision = Entry {
            revision: None,
            ..entry
        };
        assert!(collision.put(&env, scope, body.into()).is_err());
        env.editable = false;
        assert!(entry.put(&env, scope, body.into()).is_err());
        env.editable = true;
        env.resources[0].revision = Id::new_v4();
        assert!(entry.put(&env, scope, body.into()).is_err());
        env.resources[0].revision = revision;
        env.resources[0].media = "text/plain".into();
        assert!(Entry::visible(&env, scope).is_empty());
        assert!(entry.put(&env, scope, body.into()).is_err());
        env.resources[0].media = "text/markdown".into();
        env.resources[0].home = Id::new_v4();
        assert!(Entry::visible(&env, scope).is_empty());
        assert!(entry.put(&env, scope, body.into()).is_err());
        env.resources.clear();
        assert!(entry.put(&env, scope, body.into()).is_err());
        env.scopes.clear();
        assert!(fresh.put(&env, scope, body.into()).is_err());
    }

    #[test]
    fn independent_native_documents_round_trip_without_parsing_any_body() {
        let scope = Id::from_u128(42);
        let day = Period::new(Scale::Day, "2026-12-21".parse().unwrap()).unwrap();
        let t = 1_798_000_000_999;
        let one = address(scope, day, t, [0, 0]);
        let two = address(scope, day, t, [0, 1]);
        assert_ne!(one, two);
        for id in [one, two] {
            let revision = Id::new_v4();
            let entry = Entry::decode(scope, id, Some(revision)).unwrap();
            assert_eq!(entry.period, day);
            assert_eq!(entry.created.timestamp_millis(), t);
            assert_eq!(entry.revision, Some(revision));
            assert!(Entry::decode(Id::from_u128(1), id, None).is_none());
        }
        for page in PAGES {
            assert!(Entry::decode(scope, day.id(scope, page), None).is_none());
        }
        assert!(Entry::decode(scope, Id::new_v4(), None).is_none());
        assert_ne!(one, address(scope, day.step(1).unwrap(), t, [0, 0]));
    }
}
