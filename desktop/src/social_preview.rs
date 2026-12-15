use crate::rich_editor::RichEditor;
use crate::*;
use notatnik_core::note_links::NoteLink;
use notatnik_core::social_preview::{PreviewSource, Provider};
use std::sync::{Arc, OnceLock};

struct SocialPreview;

struct Card {
    title: String,
    detail: String,
    image: Option<Arc<RenderImage>>,
}

impl Asset for SocialPreview {
    type Source = PreviewSource;
    type Output = Option<Arc<Card>>;

    fn load(
        source: PreviewSource,
        cx: &mut App,
    ) -> impl Future<Output = Self::Output> + Send + 'static {
        cx.background_executor().spawn(async move {
            let json = download(&source.endpoint, 256 * 1024)?;
            let data = serde_json::from_slice(&json).ok()?;
            let metadata = source.metadata(&data)?;
            let image = metadata.image.and_then(|url| load_image(url.as_str()));
            Some(Arc::new(Card {
                title: metadata.title,
                detail: metadata.detail,
                image,
            }))
        })
    }
}

fn download(url: &str, limit: u64) -> Option<Vec<u8>> {
    static AGENT: OnceLock<ureq::Agent> = OnceLock::new();
    AGENT
        .get_or_init(|| {
            ureq::Agent::config_builder()
                .tls_config(
                    ureq::tls::TlsConfig::builder()
                        .provider(ureq::tls::TlsProvider::NativeTls)
                        .root_certs(ureq::tls::RootCerts::WebPki)
                        .build(),
                )
                .max_redirects(0)
                .timeout_global(Some(Duration::from_secs(5)))
                .build()
                .into()
        })
        .get(url)
        .call()
        .ok()?
        .body_mut()
        .with_config()
        .limit(limit)
        .read_to_vec()
        .ok()
}

fn load_image(url: &str) -> Option<Arc<RenderImage>> {
    let bytes = download(url, 5 * 1024 * 1024)?;
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .ok()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(4096);
    limits.max_image_height = Some(4096);
    limits.max_alloc = Some(64 * 1024 * 1024);
    reader.limits(limits);
    let mut pixels = reader.decode().ok()?.thumbnail(960, 720).into_rgba8();
    for pixel in pixels.chunks_exact_mut(4) {
        pixel.swap(0, 2);
    }
    Some(Arc::new(RenderImage::new([image::Frame::new(pixels)])))
}

impl Notebook {
    pub fn social_preview_card(
        &self,
        editor: &Entity<RichEditor>,
        (block, run): (usize, usize),
        link: &NoteLink,
        source: PreviewSource,
        can_collapse: bool,
        w: &mut Window,
        cx: &mut Cx,
    ) -> impl IntoElement {
        let c = self.colors();
        let name = source.provider.label();
        let badge = match source.provider {
            Provider::X => "𝕏",
            Provider::Bluesky => "🦋",
            Provider::YouTube => "▶",
        };
        let asset = w.use_asset::<SocialPreview>(&source, cx);
        let card = asset.as_ref().and_then(Option::as_deref);
        let title = card
            .filter(|card| !card.title.is_empty())
            .map_or_else(|| link.label(), |card| card.title.clone());
        let open = link.clone();
        let mut actions = row().gap_1().flex_none().child(
            tip_btn_plain(
                cx,
                "open-social-preview",
                icon(I::ExternalLink).size(px(15.)),
                self.t("Otwórz link", "Open link"),
                move |s, w, cx| s.follow_note_link(&open, w, cx),
            )
            .size(px(28.))
            .px_0()
            .text_color(c.dim)
            .hover(|d| d.bg(c.wash)),
        );
        if can_collapse {
            let editor = editor.clone();
            let expected = link.clone();
            actions = actions.child(
                tip_btn_plain(
                    cx,
                    "collapse-social-preview",
                    icon(I::Minimize2).size(px(15.)),
                    self.t("Zwiń do chipa", "Collapse to chip"),
                    move |_, _, cx| {
                        editor.update(cx, |ed, cx| {
                            ed.toggle_link_preview(block, run, &expected, cx);
                        })
                    },
                )
                .size(px(28.))
                .px_0()
                .text_color(c.dim)
                .hover(|d| d.bg(c.wash)),
            );
        }
        col()
            .id(SharedString::from(format!("social-preview-{block}-{run}")))
            .w_full()
            .max_w(px(440.))
            .mt(px(7.))
            .mb(px(6.))
            .p(px(10.))
            .gap(px(8.))
            .rounded(px(14.))
            .border_1()
            .border_color(c.line)
            .bg(c.paper)
            .cursor_default()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                row()
                    .gap_2()
                    .items_center()
                    .child(
                        row()
                            .size(px(32.))
                            .justify_center()
                            .rounded(px(9.))
                            .flex_none()
                            .bg(c.peach)
                            .text_color(c.red)
                            .text_size(px(16.))
                            .child(badge),
                    )
                    .child(
                        col()
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .truncate()
                                    .text_size(px(11.))
                                    .text_color(c.dim)
                                    .child(name),
                            )
                            .child(
                                div()
                                    .truncate()
                                    .text_size(px(14.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(title),
                            ),
                    )
                    .child(actions),
            )
            .when_some(card.filter(|card| !card.detail.is_empty()), |d, card| {
                d.child(
                    div()
                        .text_size(px(13.))
                        .line_height(px(19.))
                        .line_clamp(3)
                        .child(card.detail.clone()),
                )
            })
            .when_some(card.and_then(|card| card.image.clone()), |d, image| {
                d.child(
                    div()
                        .w_full()
                        .h(px(174.))
                        .overflow_hidden()
                        .rounded(px(9.))
                        .bg(c.wash)
                        .child(img(image).size_full().object_fit(ObjectFit::Contain)),
                )
            })
            .when(asset.is_none(), |d| {
                d.child(div().h(px(3.)).w(px(52.)).rounded_full().bg(c.peach))
            })
    }
}
