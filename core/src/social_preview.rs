use serde_json::Value;
use url::Url;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Provider {
    X,
    Bluesky,
    YouTube,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct PreviewSource {
    pub provider: Provider,
    pub endpoint: String,
}

pub struct PreviewMetadata {
    pub title: String,
    pub detail: String,
    pub image: Option<Url>,
}

impl Provider {
    pub fn label(self) -> &'static str {
        match self {
            Self::X => "X / Twitter",
            Self::Bluesky => "Bluesky",
            Self::YouTube => "YouTube",
        }
    }

    fn image(self, value: &str) -> Option<Url> {
        let mut url = Url::parse(value).ok()?;
        if !is_public_https(&url) {
            return None;
        }
        let host = url.host_str()?;
        match self {
            Self::X if host == "pbs.twimg.com" => {
                if url.query() == Some("name=orig") {
                    url.set_query(Some("name=medium"));
                }
                Some(url)
            }
            Self::Bluesky if host == "cdn.bsky.app" => {
                if let Some(path) = url.path().strip_prefix("/img/feed_fullsize/") {
                    url.set_path(&format!("/img/feed_thumbnail/{path}"));
                }
                Some(url)
            }
            Self::YouTube if host == "i.ytimg.com" => Some(url),
            _ => None,
        }
    }
}

fn is_public_https(url: &Url) -> bool {
    url.scheme() == "https"
        && url.username().is_empty()
        && url.password().is_none()
        && url.port().is_none()
}

fn valid_key(key: &str, max: usize, punctuation: &[u8]) -> bool {
    !key.is_empty()
        && key.len() <= max
        && key
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || punctuation.contains(&byte))
}

impl PreviewSource {
    pub fn for_url(url: &Url) -> Option<Self> {
        if !is_public_https(url) {
            return None;
        }
        let host = url.host_str()?;
        let host = host
            .strip_prefix("www.")
            .or_else(|| host.strip_prefix("mobile."))
            .unwrap_or(host);
        let mut path = url.path_segments()?;
        let first = path.next()?;
        let (provider, endpoint) = match host {
            "x.com" | "twitter.com" => {
                let id = match (first, path.next()?) {
                    ("i", "web") if path.next()? == "status" => path.next()?,
                    (_, "status") => path.next()?,
                    _ => return None,
                };
                if id.is_empty() || id.len() > 20 || !id.bytes().all(|byte| byte.is_ascii_digit()) {
                    return None;
                }
                (
                    Provider::X,
                    format!("https://api.fxtwitter.com/2/status/{id}"),
                )
            }
            "bsky.app" if first == "profile" => {
                let handle = path.next()?;
                if path.next()? != "post" {
                    return None;
                }
                let key = path.next()?;
                if !valid_key(handle, 253, b".-:") || !valid_key(key, 64, b"-_") {
                    return None;
                }
                (
                    Provider::Bluesky,
                    format!("https://api.fxbsky.app/2/status/{handle}/{key}"),
                )
            }
            "youtube.com" | "m.youtube.com" | "youtu.be" => {
                let id = match (host, first) {
                    ("youtu.be", id) => id.to_owned(),
                    (_, "shorts" | "live" | "embed") => path.next()?.to_owned(),
                    (_, "watch") => url
                        .query_pairs()
                        .find(|(key, _)| key == "v")?
                        .1
                        .into_owned(),
                    _ => return None,
                };
                if id.len() != 11 || !valid_key(&id, 11, b"-_") {
                    return None;
                }
                (
                    Provider::YouTube,
                    format!(
                        "https://www.youtube.com/oembed?url=https%3A%2F%2Fyoutu.be%2F{id}&format=json"
                    ),
                )
            }
            _ => return None,
        };
        Some(Self { provider, endpoint })
    }

    pub fn metadata(&self, data: &Value) -> Option<PreviewMetadata> {
        let (title, detail, image) = match self.provider {
            Provider::YouTube => (
                trimmed(&data["title"], 180),
                trimmed(&data["author_name"], 100),
                data["thumbnail_url"]
                    .as_str()
                    .and_then(|image| self.provider.image(image)),
            ),
            provider => {
                let post = &data["status"];
                if post["type"].as_str()? != "status" {
                    return None;
                }
                let author = &post["author"];
                let mut title = trimmed(&author["name"], 100);
                if title.is_empty() {
                    title = trimmed(&author["display_name"], 100);
                }
                if title.is_empty() {
                    title = trimmed(&author["screen_name"], 100);
                }
                (
                    title,
                    trimmed(&post["text"], 340),
                    post_image(provider, post).or_else(|| post_image(provider, &post["quote"])),
                )
            }
        };
        if title.is_empty() && detail.is_empty() && image.is_none() {
            return None;
        }
        Some(PreviewMetadata {
            title,
            detail,
            image,
        })
    }
}

fn trimmed(value: &Value, limit: usize) -> String {
    let value = value.as_str().unwrap_or_default().trim();
    let mut chars = value
        .chars()
        .filter(|ch| !ch.is_control() || matches!(ch, '\n' | '\t'));
    let mut result: String = chars.by_ref().take(limit).collect();
    if chars.next().is_some() {
        result.push('…');
    }
    result
}

fn post_image(provider: Provider, post: &Value) -> Option<Url> {
    let media = &post["media"];
    ["photos", "videos"]
        .into_iter()
        .flat_map(|key| media[key].as_array().into_iter().flatten())
        .find_map(|item| {
            let image = if item["type"].as_str() == Some("photo") {
                &item["url"]
            } else {
                &item["thumbnail_url"]
            };
            provider.image(image.as_str()?)
        })
        .or_else(|| provider.image(media["external"]["thumbnail_url"].as_str()?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn x_aliases_share_an_endpoint_and_drop_tracking_parameters() {
        let source = |url| PreviewSource::for_url(&Url::parse(url).unwrap());
        assert_eq!(
            source("https://x.com/i/web/status/123?s=20"),
            source("https://mobile.twitter.com/sputnik/status/123/photo/1"),
        );
        assert!(source("https://x.com/sputnik/status/123").is_some());
        assert!(source("https://x.com.evil.example/sputnik/status/123").is_none());
        assert!(source("https://user:pass@x.com/sputnik/status/123").is_none());
    }

    #[test]
    fn x_uses_the_post_media_and_ignores_untrusted_image_hosts() {
        let source =
            PreviewSource::for_url(&Url::parse("https://x.com/sputnik/status/123").unwrap())
                .unwrap();
        let metadata = source
            .metadata(&json!({ "status": {
                "type": "status", "text": "Post", "author": { "name": "Sputnik" },
                "media": { "photos": [
                    { "type": "photo", "url": "https://127.0.0.1/local" },
                    { "type": "photo", "url": "https://pbs.twimg.com/media/photo.jpg" },
                ] }
            }}))
            .unwrap();
        assert_eq!(metadata.title, "Sputnik");
        assert_eq!(metadata.detail, "Post");
        assert_eq!(
            metadata.image.unwrap().as_str(),
            "https://pbs.twimg.com/media/photo.jpg"
        );
        assert!(
            source
                .metadata(&json!({ "status": { "type": "tombstone" } }))
                .is_none()
        );
    }
}
