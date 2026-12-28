//! Local matching shared by the two workspace clients. Text is never a command.
use mcbtodo_client::model::Id;
use unicode_normalization::UnicodeNormalization;

fn fold(text: &str) -> String {
    text.nfkc().flat_map(char::to_lowercase).collect()
}

pub(crate) struct Query {
    text: String,
    terms: Vec<String>,
}

impl Query {
    pub(crate) fn new(raw: &str) -> Self {
        let text = fold(raw.trim());
        let mut words = text.clone();
        // Prefer literal phrases. Fall back to the meaningful part of a
        // question, without guessing an answer or contacting a model.
        for phrase in [
            "请帮我",
            "帮我",
            "请问",
            "查找",
            "找一下",
            "有哪些",
            "什么时候",
            "在哪里",
            "怎么样",
            "现在",
            "相关的",
            "谁在",
            "谁负责",
            "怎么",
            "是否",
            "为什么",
            "哪个",
            "了吗",
            "吗",
        ] {
            if words.contains(phrase) {
                words = words.replace(phrase, " ");
            }
        }
        let mut terms = Vec::new();
        for word in words
            .split(|c: char| c.is_whitespace() || "，。！？、；,!?;：“”「」".contains(c))
            .filter(|w| {
                w.chars().count() >= 2
                    && *w != text
                    && !matches!(
                        *w,
                        "开始"
                            | "完成"
                            | "进度"
                            | "如何"
                            | "关于"
                            | "负责"
                            | "find"
                            | "please"
                            | "the"
                            | "what"
                            | "which"
                            | "when"
                            | "where"
                            | "is"
                            | "are"
                            | "of"
                            | "for"
                    )
            })
        {
            if !terms.iter().any(|s| s == word) {
                terms.push(word.to_owned());
            }
            if terms.len() == 12 {
                break;
            }
        }
        Self { text, terms }
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    pub(crate) fn rank(&self, id: Id, title: &str) -> Option<u8> {
        let q = &self.text;
        let number = q.strip_prefix('#').unwrap_or(q);
        let key = id.to_string();
        if number == key
            || (number.len() == 32 && number == id.simple().to_string())
            || (number.len() == 8 && key.starts_with(number))
            || (number.len() == 4 && key.ends_with(number))
        {
            return Some(0);
        }
        if q.starts_with('#') && !number.is_empty() && key.starts_with(number) {
            return Some(2);
        }
        self.title(title)
    }

    /// The Markdown inspector also displays fragments from compact UUIDs.
    pub(crate) fn markdown(&self, id: Id, title: &str) -> Option<u8> {
        let number = self.text.trim_start_matches(['#', '.']);
        let by_id = number.len() != self.text.len();
        if !number.is_empty()
            && number.chars().all(|c| c.is_ascii_hexdigit() || c == '-')
            && (id.to_string().contains(number) || id.simple().to_string().contains(number))
        {
            return Some(if number.len() >= 4 || by_id { 0 } else { 6 });
        }
        (!by_id).then(|| self.title(title)).flatten()
    }

    pub(crate) fn title(&self, title: &str) -> Option<u8> {
        if self.is_empty() {
            return Some(5);
        }
        let q = &self.text;
        let title = fold(title);
        if title == *q {
            return Some(1);
        }
        if title.starts_with(q) {
            return Some(2);
        }
        if title.contains(q) {
            return Some(3);
        }
        let mut text = title.chars();
        if q.chars().all(|c| text.any(|v| v == c)) {
            return Some(4);
        }
        let found = self
            .terms
            .iter()
            .filter(|t| title.contains(t.as_str()))
            .count();
        (found > 0).then_some(if found == self.terms.len() { 5 } else { 7 })
    }

    /// Only a bounded matching excerpt survives a body scan.
    pub(crate) fn excerpt(&self, text: &str) -> Option<String> {
        if text.is_empty() || self.is_empty() {
            return None;
        }
        let normalized;
        let (source, pos) = if let Some(n) = text.find(&self.text) {
            (text, n)
        } else {
            normalized = fold(text);
            let pos = normalized.find(&self.text).or_else(|| {
                self.terms
                    .iter()
                    .filter_map(|term| normalized.find(term))
                    .min()
            })?;
            (normalized.as_str(), pos)
        };
        let start = source[..pos]
            .char_indices()
            .rev()
            .nth(10)
            .map_or(0, |(n, _)| n);
        let end = source[start..]
            .char_indices()
            .nth(52)
            .map_or(source.len(), |(n, _)| start + n);
        let excerpt = source[start..end]
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        Some(format!(
            "{}{}{}",
            if start > 0 { "…" } else { "" },
            excerpt,
            if end < source.len() { "…" } else { "" }
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn literal_titles_beat_words_in_a_question_and_id_fragments_are_not_commands() {
        let id = Id::from_u128(0xCAFE);
        let query = Query::new("请问片尾字幕什么时候开始？");
        assert!(query.title("片尾字幕").is_some());
        assert!(
            query.title("片尾字幕").unwrap() > query.title("请问片尾字幕什么时候开始？").unwrap()
        );
        assert_eq!(query.excerpt("讨论单独开始。"), None);
        assert_eq!(Query::new("…ＣＡＦＥ").markdown(id, "同名"), Some(0));
        assert_eq!(Query::new("#abc").markdown(id, "#abc"), None);
        assert_eq!(Query::new("/done").rank(id, "确认工作"), None);
    }
}
