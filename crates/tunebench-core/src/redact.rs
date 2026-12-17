use std::sync::{Arc, RwLock};

use crate::import::is_channel_id;

pub const HIDDEN: &str = "[hidden]";

pub fn redact_urls(text: &str) -> String {
    text.split(' ')
        .map(|w| match w.find("://") {
            Some(i) => {
                let host_end = w[i + 3..].find('/').map(|e| i + 3 + e).unwrap_or(w.len());
                let tail = if w.ends_with(':') { ":" } else { "" };
                format!("{}/...{tail}", &w[..host_end])
            }
            None => w.to_string(),
        })
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn redact_channel_ids(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut word = String::new();
    let flush = |word: &mut String, out: &mut String| {
        if is_channel_id(word) {
            out.push_str(HIDDEN);
        } else {
            out.push_str(word);
        }
        word.clear();
    };
    for c in text.chars() {
        if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
            word.push(c);
        } else {
            flush(&mut word, &mut out);
            out.push(c);
        }
    }
    flush(&mut word, &mut out);
    out
}

#[derive(Clone, Default)]
pub struct Redactor {
    names: Arc<RwLock<Vec<String>>>,
}

impl Redactor {
    pub fn new() -> Redactor {
        Redactor::default()
    }

    pub fn hide_names(&self, names: impl IntoIterator<Item = String>) {
        let mut v: Vec<String> = names.into_iter().filter(|n| !n.trim().is_empty()).collect();
        v.sort_by_key(|n| std::cmp::Reverse(n.len()));
        v.dedup();
        if let Ok(mut w) = self.names.write() {
            *w = v;
        }
    }

    pub fn hide_channels_of(&self, store: &crate::Store) -> crate::store::Result<()> {
        let names = store
            .channels()?
            .into_iter()
            .flat_map(|c| std::iter::once(c.title).chain(c.handle));
        self.hide_names(names);
        Ok(())
    }

    pub fn redact(&self, text: &str) -> String {
        let mut s = redact_channel_ids(&redact_urls(text));
        if let Ok(names) = self.names.read() {
            for n in names.iter() {
                if s.contains(n.as_str()) {
                    s = s.replace(n.as_str(), HIDDEN);
                }
            }
        }
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signed_stream_urls_keep_only_their_host() {
        let s = redact_urls(
            "Failed to open https://rr3---sn-x.googlevideo.com/videoplayback?expire=1&sig=AE0s: 403",
        );
        assert_eq!(
            s,
            "Failed to open https://rr3---sn-x.googlevideo.com/...: 403"
        );
    }

    #[test]
    fn channel_ids_names_and_handles_are_hidden() {
        let r = Redactor::new();
        r.hide_names([
            "Made Up Beats".to_string(),
            "@madeup".to_string(),
            String::new(),
        ]);
        let s = r.redact(
            "feed UCaaaaaaaaaaaaaaaaaaaaaa (Made Up Beats, @madeup) failed: https://www.youtube.com/feeds/videos.xml?channel_id=UCaaaaaaaaaaaaaaaaaaaaaa",
        );
        assert!(!s.contains("UCaaaa"), "{s}");
        assert!(!s.contains("Made Up"), "{s}");
        assert!(!s.contains("@madeup"), "{s}");
        assert!(s.contains("https://www.youtube.com/..."), "{s}");
        assert_eq!(
            redact_channel_ids("video Ly5j7aL96Qg UC_short"),
            "video Ly5j7aL96Qg UC_short"
        );
    }
}
