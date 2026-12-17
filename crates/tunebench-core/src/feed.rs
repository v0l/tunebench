use std::time::Duration;

use chrono::DateTime;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FeedEntry {
    pub video_id: String,
    pub channel_id: String,
    pub title: String,
    pub author: String,
    pub published_ms: i64,
    pub thumbnail: Option<String>,
    pub views: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Feed {
    pub channel_id: Option<String>,
    pub title: Option<String>,
    pub max_age: Option<Duration>,
    pub entries: Vec<FeedEntry>,
}

pub const FEED_URL: &str = "https://www.youtube.com/feeds/videos.xml?channel_id=";
pub const WATCH_URL: &str = "https://www.youtube.com/watch?v=";

pub const FEED_URL_VAR: &str = "TUNEBENCH_FEED_URL";

pub fn feed_url(channel_id: &str) -> String {
    let base = std::env::var(FEED_URL_VAR)
        .ok()
        .filter(|b| !b.is_empty())
        .unwrap_or_else(|| FEED_URL.into());
    format!("{base}{channel_id}")
}

pub fn watch_url(video_id: &str) -> String {
    format!("{WATCH_URL}{video_id}")
}

pub fn parse_time_ms(s: &str) -> Option<i64> {
    DateTime::parse_from_rfc3339(s.trim())
        .ok()
        .map(|t| t.timestamp_millis())
}

fn child<'a>(node: roxmltree::Node<'a, 'a>, name: &str) -> Option<roxmltree::Node<'a, 'a>> {
    node.descendants()
        .find(|n| n.is_element() && n.tag_name().name() == name)
}

fn child_text(node: roxmltree::Node, name: &str) -> Option<String> {
    node.children()
        .find(|n| n.is_element() && n.tag_name().name() == name)
        .and_then(|n| n.text())
        .map(|t| t.trim().to_string())
}

pub fn parse_cache_control(value: &str) -> Option<Duration> {
    value.split(',').find_map(|part| {
        let mut d = part.trim().split('=');
        if d.next()?.trim().eq_ignore_ascii_case("max-age") {
            d.next()?
                .trim()
                .parse::<u64>()
                .ok()
                .map(Duration::from_secs)
        } else {
            None
        }
    })
}

pub fn parse_feed(xml: &str, cache_control: Option<&str>) -> Result<Feed, String> {
    let doc = roxmltree::Document::parse(xml).map_err(|e| format!("feed is not XML: {e}"))?;
    let root = doc.root_element();
    if root.tag_name().name() != "feed" {
        return Err(format!(
            "feed root is <{}>, expected an Atom <feed>",
            root.tag_name().name()
        ));
    }
    let channel_id = child_text(root, "channelId").map(|id| {
        if id.starts_with("UC") {
            id
        } else {
            format!("UC{id}")
        }
    });
    let title = child_text(root, "title");
    let mut entries = Vec::new();
    for e in root
        .children()
        .filter(|n| n.is_element() && n.tag_name().name() == "entry")
    {
        let Some(video_id) = child_text(e, "videoId") else {
            log::warn!("feed entry without a videoId skipped");
            continue;
        };
        let Some(published_ms) = child_text(e, "published").and_then(|p| parse_time_ms(&p)) else {
            log::warn!("feed entry {video_id} has no readable published time, skipped");
            continue;
        };
        let entry_channel = child_text(e, "channelId")
            .or_else(|| channel_id.clone())
            .unwrap_or_default();
        let author = child(e, "author")
            .and_then(|a| child_text(a, "name"))
            .or_else(|| title.clone())
            .unwrap_or_default();
        let thumbnail = child(e, "thumbnail")
            .and_then(|t| t.attribute("url"))
            .map(str::to_string);
        let views = child(e, "statistics")
            .and_then(|s| s.attribute("views"))
            .and_then(|v| v.parse().ok());
        entries.push(FeedEntry {
            title: child_text(e, "title").unwrap_or_else(|| video_id.clone()),
            video_id,
            channel_id: entry_channel,
            author,
            published_ms,
            thumbnail,
            views,
        });
    }
    Ok(Feed {
        channel_id,
        title,
        max_age: cache_control.and_then(parse_cache_control),
        entries,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    pub const SAMPLE: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<feed xmlns:yt="http://www.youtube.com/xml/schemas/2015" xmlns:media="http://search.yahoo.com/mrss/" xmlns="http://www.w3.org/2005/Atom">
 <link rel="self" href="http://www.youtube.com/feeds/videos.xml?channel_id=UCaaaaaaaaaaaaaaaaaaaaaa"/>
 <id>yt:channel:aaaaaaaaaaaaaaaaaaaaaa</id>
 <yt:channelId>aaaaaaaaaaaaaaaaaaaaaa</yt:channelId>
 <title>Made Up Beats</title>
 <author><name>Made Up Beats</name></author>
 <published>2015-01-01T00:00:00+00:00</published>
 <entry>
  <id>yt:video:vid00000002</id>
  <yt:videoId>vid00000002</yt:videoId>
  <yt:channelId>UCaaaaaaaaaaaaaaaaaaaaaa</yt:channelId>
  <title>Second &amp; Newer</title>
  <link rel="alternate" href="https://www.youtube.com/watch?v=vid00000002"/>
  <author><name>Made Up Beats</name></author>
  <published>2026-12-15T15:09:30+00:00</published>
  <updated>2026-12-16T06:18:51+00:00</updated>
  <media:group>
   <media:title>Second &amp; Newer</media:title>
   <media:thumbnail url="https://i1.ytimg.com/vi/vid00000002/hqdefault.jpg" width="480" height="360"/>
   <media:community>
    <media:starRating count="3" average="5.00" min="1" max="5"/>
    <media:statistics views="47710"/>
   </media:community>
  </media:group>
 </entry>
 <entry>
  <yt:videoId>vid00000001</yt:videoId>
  <yt:channelId>UCaaaaaaaaaaaaaaaaaaaaaa</yt:channelId>
  <title>First</title>
  <author><name>Made Up Beats</name></author>
  <published>2026-12-10T10:00:00+01:00</published>
 </entry>
 <entry>
  <yt:videoId>vidbadtime00</yt:videoId>
  <title>Broken</title>
  <published>yesterday</published>
 </entry>
</feed>"#;

    #[test]
    fn a_youtube_atom_feed_gives_entries_with_times_thumbnails_and_views() {
        let f = parse_feed(SAMPLE, Some("max-age=900")).unwrap();
        assert_eq!(f.max_age, Some(Duration::from_secs(900)));
        assert_eq!(f.channel_id.as_deref(), Some("UCaaaaaaaaaaaaaaaaaaaaaa"));
        assert_eq!(f.title.as_deref(), Some("Made Up Beats"));
        assert_eq!(f.entries.len(), 2);
        let a = &f.entries[0];
        assert_eq!(a.video_id, "vid00000002");
        assert_eq!(a.title, "Second & Newer");
        assert_eq!(a.author, "Made Up Beats");
        assert_eq!(a.channel_id, "UCaaaaaaaaaaaaaaaaaaaaaa");
        assert_eq!(a.views, Some(47710));
        assert_eq!(
            a.thumbnail.as_deref(),
            Some("https://i1.ytimg.com/vi/vid00000002/hqdefault.jpg")
        );
        assert_eq!(
            a.published_ms,
            parse_time_ms("2026-12-15T15:09:30Z").unwrap()
        );
        assert_eq!(
            f.entries[1].published_ms,
            parse_time_ms("2026-12-10T09:00:00Z").unwrap()
        );
        assert_eq!(f.entries[1].views, None);
    }

    #[test]
    fn a_page_that_is_not_a_feed_is_an_error() {
        assert!(parse_feed("<html><body>consent</body></html>", None).is_err());
        assert!(parse_feed("not xml", None).is_err());
    }

    #[test]
    fn the_cache_control_header_gives_the_max_age_the_feed_asked_for() {
        assert_eq!(
            parse_cache_control("max-age=900"),
            Some(Duration::from_secs(900))
        );
        assert_eq!(
            parse_cache_control("public, max-age=900, must-revalidate"),
            Some(Duration::from_secs(900))
        );
        assert_eq!(parse_cache_control("no-cache, no-store"), None);
        assert_eq!(parse_cache_control("max-age"), None);
        assert_eq!(parse_cache_control("max-age=lots"), None);
    }

    #[test]
    fn urls_are_built_from_ids() {
        assert_eq!(
            feed_url("UCx"),
            "https://www.youtube.com/feeds/videos.xml?channel_id=UCx"
        );
        assert_eq!(watch_url("abc"), "https://www.youtube.com/watch?v=abc");
    }
}
