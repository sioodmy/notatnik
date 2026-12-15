use super::*;
use gpui_component::{scroll::Scrollbar, v_virtual_list};

impl Notebook {
    pub fn pdf_viewer_view(&mut self, w: &Window, cx: &Cx) -> Div {
        let Some(viewer) = &mut self.pdf_viewer else {
            return col();
        };
        viewer.prepare_layout(w.viewport_size());
        let viewer = self.pdf_viewer.as_ref().unwrap();
        let c = self.colors();
        let indexing = viewer.index.is_none();
        let can_highlight = viewer
            .text_page(viewer.page)
            .is_some_and(TextPage::has_geometry);
        let pager = row()
            .flex_none()
            .gap_1()
            .rounded_lg()
            .bg(c.wash)
            .px_1()
            .child(
                pdf_button(
                    cx,
                    "pdf-previous",
                    I::ChevronLeft,
                    self.t("Poprzednia strona", "Previous page"),
                    false,
                    c,
                    |s, _, _| s.step_pdf_page(-1),
                )
                .opacity(if viewer.page == 1 { 0.4 } else { 1.0 }),
            )
            .child(
                div()
                    .whitespace_nowrap()
                    .px_1()
                    .min_w(px(52.))
                    .text_center()
                    .text_size(px(12.))
                    .child(format!("{} / {}", viewer.page, viewer.total_pages())),
            )
            .child(
                pdf_button(
                    cx,
                    "pdf-next",
                    I::ChevronRight,
                    self.t("Następna strona", "Next page"),
                    false,
                    c,
                    |s, _, _| s.step_pdf_page(1),
                )
                .opacity(if viewer.page == viewer.total_pages() {
                    0.4
                } else {
                    1.0
                }),
            );

        let zoom = row()
            .flex_none()
            .gap_1()
            .rounded_lg()
            .bg(c.wash)
            .px_1()
            .child(pdf_button(
                cx,
                "pdf-zoom-out",
                I::ZoomOut,
                self.t("Pomniejsz", "Zoom out"),
                false,
                c,
                |s, _, _| s.zoom_pdf(-0.2),
            ))
            .child(
                tip_btn(
                    cx,
                    "pdf-zoom-reset",
                    format!("{}%", (viewer.zoom * 100.).round()),
                    self.t("Dopasuj szerokość", "Fit width"),
                    |s, _, _| s.zoom_pdf(0.0),
                )
                .h(px(28.))
                .px_1()
                .text_size(px(12.)),
            )
            .child(pdf_button(
                cx,
                "pdf-zoom-in",
                I::ZoomIn,
                self.t("Powiększ", "Zoom in"),
                false,
                c,
                |s, _, _| s.zoom_pdf(0.2),
            ));

        let toolbar = row()
            .w_full()
            .flex_none()
            .h(px(48.))
            .px_3()
            .gap_2()
            .id("pdf-toolbar")
            .overflow_x_scroll()
            .bg(c.paper)
            .border_b_1()
            .border_color(c.line)
            .child(pdf_button(
                cx,
                "pdf-back",
                I::ArrowLeft,
                self.t("Wróć", "Back"),
                false,
                c,
                |s, w, cx| s.dismiss(w, cx),
            ))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(viewer.title.clone()),
            )
            .child(pdf_button(
                cx,
                "pdf-thumbs",
                I::PanelLeft,
                self.t("Miniatury", "Thumbnails"),
                viewer.show_thumbs && !viewer.search_open,
                c,
                |s, w, cx| {
                    if s.pdf_viewer.as_ref().is_some_and(|v| v.search_open) {
                        s.close_pdf_search(w, cx);
                        if let Some(viewer) = &mut s.pdf_viewer {
                            viewer.show_thumbs = true;
                        }
                    } else if let Some(viewer) = &mut s.pdf_viewer {
                        viewer.show_thumbs = !viewer.show_thumbs;
                    }
                },
            ))
            .child(pager)
            .child(zoom)
            .child(pdf_button(
                cx,
                "pdf-extracted",
                I::FileText,
                self.t("Tekst strony", "Page text"),
                viewer.show_text,
                c,
                |s, _, _| {
                    if let Some(viewer) = &mut s.pdf_viewer {
                        viewer.show_text = !viewer.show_text;
                    }
                },
            ))
            .when(viewer.writable, |toolbar| {
                let undo = viewer
                    .annotations
                    .iter()
                    .any(|annotation| annotation.page == viewer.page);
                let highlight_tip = if indexing {
                    self.t("Odczytywanie tekstu…", "Reading text…")
                } else if !can_highlight {
                    self.t("Brak tekstu do zakreślenia", "No text to highlight")
                } else {
                    self.t(
                        "Przeciągnij po tekście, aby go zakreślić",
                        "Drag across text to highlight it",
                    )
                };
                toolbar.child(
                    row()
                        .flex_none()
                        .gap_1()
                        .rounded_lg()
                        .bg(c.wash)
                        .px_1()
                        .child(pdf_button(
                            cx,
                            "pdf-tool-read",
                            I::MousePointer2,
                            self.t("Czytaj", "Read"),
                            viewer.tool == Tool::Read,
                            c,
                            |s, _, _| s.set_pdf_tool(Tool::Read),
                        ))
                        .child(pdf_button(
                            cx,
                            "pdf-tool-ink",
                            I::Pencil,
                            self.t("Rysuj po stronie", "Draw on the page"),
                            viewer.tool == Tool::Ink,
                            c,
                            |s, _, _| s.set_pdf_tool(Tool::Ink),
                        ))
                        .child(
                            pdf_button(
                                cx,
                                "pdf-tool-highlight",
                                I::Highlighter,
                                highlight_tip,
                                viewer.tool == Tool::Highlight && can_highlight,
                                c,
                                move |s, _, _| {
                                    if can_highlight {
                                        s.set_pdf_tool(Tool::Highlight);
                                    }
                                },
                            )
                            .opacity(if can_highlight {
                                1.0
                            } else {
                                0.45
                            }),
                        )
                        .child(
                            pdf_button(
                                cx,
                                "pdf-undo",
                                I::Undo2,
                                self.t("Cofnij adnotację (Ctrl+Z)", "Undo annotation (Ctrl+Z)"),
                                false,
                                c,
                                |s, w, cx| s.undo_pdf_annotation(w, cx),
                            )
                            .opacity(if undo { 1.0 } else { 0.4 }),
                        ),
                )
            })
            .child(pdf_button(
                cx,
                "pdf-theme",
                I::Contrast,
                self.t("Kolory motywu PDF", "Theme colors for PDF"),
                viewer.recolor,
                c,
                |s, _, _| {
                    if let Some(viewer) = &mut s.pdf_viewer {
                        viewer.recolor = !viewer.recolor;
                    }
                },
            ))
            .child(pdf_button(
                cx,
                "pdf-search",
                I::Search,
                self.t("Szukaj w PDF (Ctrl+F)", "Find in PDF (Ctrl+F)"),
                viewer.search_open,
                c,
                |s, w, cx| {
                    if s.pdf_viewer
                        .as_ref()
                        .is_some_and(|viewer| viewer.search_open)
                    {
                        s.close_pdf_search(w, cx);
                    } else {
                        s.open_pdf_search(w, cx);
                    }
                },
            ))
            .child(pdf_button(
                cx,
                "pdf-copy",
                I::Download,
                self.t("Zapisz kopię PDF", "Save PDF copy"),
                false,
                c,
                |s, w, cx| s.save_pdf_copy(w, cx),
            ));

        let layout = viewer.layout.as_ref().unwrap();
        let scroll = viewer.scroll.clone();
        let painted_scroll_y = viewer.painted_scroll_y.clone();
        let stage = div()
            .relative()
            .flex_1()
            .min_w_0()
            .h_full()
            // Record the clamped offset after layout so only user scrolling changes the active page.
            .on_children_prepainted(move |_, _, _| painted_scroll_y.set(scroll.offset().y))
            .child(
                v_virtual_list(
                    cx.entity(),
                    "pdf-stage",
                    layout.rows.clone(),
                    |s, indices, _, cx| s.pdf_page_rows(indices, cx),
                )
                .with_item_to_measure_index((viewer.page - 1) as usize)
                .track_scroll(&viewer.scroll),
            )
            .child(Scrollbar::new(&viewer.scroll));

        col()
            .size_full()
            .bg(c.wash)
            .text_color(c.ink)
            .child(toolbar)
            .when(viewer.search_open, |el| {
                el.child(motion::appear(
                    self.pdf_search_bar(viewer, cx),
                    "pdf-search-bar-entrance",
                    -4.,
                ))
            })
            .child(
                row()
                    .w_full()
                    .flex_1()
                    .min_h_0()
                    .items_stretch()
                    .when(viewer.search_open, |row| {
                        row.child(motion::appear(
                            self.pdf_results(viewer, w, cx),
                            "pdf-results-entrance",
                            4.,
                        ))
                    })
                    .when(!viewer.search_open && viewer.show_thumbs, |row| {
                        row.child(motion::appear(
                            col()
                                .w(px(142.))
                                .flex_none()
                                .h_full()
                                .bg(c.paper)
                                .border_r_1()
                                .border_color(c.line)
                                .child(
                                    uniform_list(
                                        "pdf-thumbs-list",
                                        viewer.total_pages() as usize,
                                        cx.processor(|s, indices, _, cx| {
                                            s.pdf_thumbnails(indices, cx)
                                        }),
                                    )
                                    .track_scroll(&viewer.thumbs_scroll)
                                    .size_full(),
                                ),
                            "pdf-thumbnails-entrance",
                            4.,
                        ))
                    })
                    .child(stage)
                    .when(viewer.show_text, |row| {
                        row.child(motion::appear(
                            self.pdf_text_drawer(viewer, w, cx),
                            "pdf-text-entrance",
                            4.,
                        ))
                    }),
            )
    }

    fn set_pdf_tool(&mut self, tool: Tool) {
        if let Some(viewer) = &mut self.pdf_viewer
            && viewer.writable
        {
            viewer.tool = tool;
            viewer.gesture = None;
        }
    }

    fn pdf_search_bar(&self, viewer: &PdfViewer, cx: &Cx) -> Div {
        let c = self.colors();
        let count = if viewer.index.is_none() {
            self.t("Odczytywanie tekstu…", "Reading text…").into()
        } else if viewer.search_hits.is_empty() {
            if viewer.search_input.read(cx).value().trim().is_empty() {
                String::new()
            } else {
                self.t("Brak wyników", "No matches").into()
            }
        } else {
            format!(
                "{} / {}",
                viewer.search_cursor + 1,
                viewer.search_hits.len()
            )
        };
        col()
            .w_full()
            .flex_none()
            .px_4()
            .py_2()
            .gap_2()
            .bg(c.paper)
            .border_b_1()
            .border_color(c.line)
            .child(
                row()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .max_w(px(360.))
                            .child(Input::new(&viewer.search_input).cleanable(true)),
                    )
                    .child(self.caption(count).whitespace_nowrap())
                    .child(pdf_button(
                        cx,
                        "pdf-result-prev",
                        I::ChevronUp,
                        self.t(
                            "Poprzednie trafienie (Shift+Enter)",
                            "Previous match (Shift+Enter)",
                        ),
                        false,
                        c,
                        |s, _, _| s.step_pdf_search(false),
                    ))
                    .child(pdf_button(
                        cx,
                        "pdf-result-next",
                        I::ChevronDown,
                        self.t("Następne trafienie (Enter)", "Next match (Enter)"),
                        false,
                        c,
                        |s, _, _| s.step_pdf_search(true),
                    ))
                    .child(space())
                    .child(pdf_button(
                        cx,
                        "pdf-search-close",
                        I::X,
                        self.t("Zamknij wyszukiwanie (Esc)", "Close search (Esc)"),
                        false,
                        c,
                        |s, w, cx| s.close_pdf_search(w, cx),
                    )),
            )
            .when(!viewer.suggestions.is_empty(), |el| {
                el.child(
                    row()
                        .gap_2()
                        .flex_wrap()
                        .children(
                            viewer
                                .suggestions
                                .iter()
                                .enumerate()
                                .map(|(i, suggestion)| {
                                    btn(
                                        cx,
                                        ("pdf-suggestion", i),
                                        div().truncate().child(suggestion.clone()),
                                        move |s, w, cx| {
                                            s.accept_pdf_suggestion(i, w, cx);
                                        },
                                    )
                                    .h(px(25.))
                                    .max_w(px(210.))
                                    .bg(c.peach)
                                    .text_color(c.red)
                                    .text_size(px(12.))
                                }),
                        ),
                )
            })
    }

    fn pdf_results(&self, viewer: &PdfViewer, w: &Window, cx: &Cx) -> Div {
        let c = self.colors();
        let count = viewer.search_hits.len();
        let query_empty = viewer.search_input.read(cx).value().trim().is_empty();
        col()
            .w(search_rail_width(w.viewport_size().width))
            .h_full()
            .flex_none()
            .bg(c.paper)
            .border_r_1()
            .border_color(c.line)
            .p_2()
            .when(count > 0, |rail| {
                rail.child(
                    uniform_list(
                        "pdf-results",
                        count,
                        cx.processor(|s, indices, _, cx| s.pdf_result_rows(indices, cx)),
                    )
                    .track_scroll(&viewer.search_scroll)
                    .size_full(),
                )
            })
            .when(count == 0, |rail| {
                rail.child(
                    self.caption(if viewer.index.is_none() {
                        self.t("Odczytywanie warstwy tekstowej…", "Reading the text layer…")
                    } else if viewer
                        .index
                        .as_ref()
                        .is_some_and(|pages| pages.iter().all(|page| page.text.trim().is_empty()))
                    {
                        self.t(
                            "Dokument nie ma warstwy tekstowej.",
                            "The document has no text layer.",
                        )
                    } else if query_empty {
                        self.t("Wpisz fragment tekstu.", "Enter text to search.")
                    } else {
                        self.t(
                            "Nie znaleziono wpisanej frazy.",
                            "The phrase was not found.",
                        )
                    })
                    .p_2(),
                )
            })
    }

    fn pdf_result_rows(&self, indices: Range<usize>, cx: &Cx) -> Vec<Div> {
        let Some(viewer) = &self.pdf_viewer else {
            return Vec::new();
        };
        let c = self.colors();
        indices
            .filter_map(|i| {
                let hit = viewer.search_hits.get(i)?;
                let text = viewer.text_page(hit.page)?;
                let selected = i == viewer.search_cursor;
                let excerpt = crate::note_search::excerpt(
                    &text.text.replace('\n', " "),
                    Some(hit.bytes.clone()),
                    24,
                    110,
                    c,
                );
                Some(
                    div().h(px(74.)).pb_1().child(
                        btn_plain(
                            cx,
                            ("pdf-result", i),
                            col()
                                .w_full()
                                .min_w_0()
                                .gap_1()
                                .child(
                                    self.caption(format!(
                                        "{} {}",
                                        self.t("Strona", "Page"),
                                        hit.page
                                    ))
                                    .text_color(if selected { c.red } else { c.dim }),
                                )
                                .child(
                                    div()
                                        .line_clamp(2)
                                        .text_size(px(12.))
                                        .line_height(px(16.))
                                        .child(excerpt),
                                ),
                            move |s, _, _| s.select_pdf_hit(i),
                        )
                        .size_full()
                        .justify_start()
                        .bg(if selected { c.peach } else { c.paper })
                        .hover(|style| style.bg(c.wash)),
                    ),
                )
            })
            .collect()
    }

    fn pdf_thumbnails(&mut self, indices: Range<usize>, cx: &Cx) -> Vec<Div> {
        let c = self.colors();
        let Some(viewer) = &mut self.pdf_viewer else {
            return Vec::new();
        };
        indices
            .map(|index| {
                let page = index as u32 + 1;
                let key = viewer.key(page, true, c);
                viewer.queue(key, &self.pdf_render);
                let active = viewer.page == page;
                let thumbnail = col()
                    .w(px(104.))
                    .h(px(130.))
                    .justify_center()
                    .items_center()
                    .overflow_hidden()
                    .child(if let Some(image) = viewer.cache.get(&key) {
                        img(ImageSource::Image(image.clone()))
                            .size_full()
                            .object_fit(ObjectFit::Contain)
                            .into_any_element()
                    } else {
                        div()
                            .size(px(44.))
                            .rounded_md()
                            .bg(c.wash)
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(icon(I::FileText).text_color(c.dim))
                            .into_any_element()
                    });
                div().h(px(172.)).px_2().py_2().child(
                    btn(
                        cx,
                        ("pdf-thumb", index),
                        col().gap_1().items_center().child(thumbnail).child(
                            div()
                                .text_size(px(11.))
                                .line_height(px(15.))
                                .child(page.to_string()),
                        ),
                        move |s, _, _| s.go_to_pdf_page(page),
                    )
                    .size_full()
                    .px_1()
                    .border_1()
                    .border_color(if active { c.red } else { c.line })
                    .bg(if active { c.peach } else { c.paper })
                    .text_color(if active { c.red } else { c.dim }),
                )
            })
            .collect()
    }

    fn pdf_text_drawer(&self, viewer: &PdfViewer, w: &Window, cx: &Cx) -> Div {
        let c = self.colors();
        let text = viewer
            .text_page(viewer.page)
            .map(|p| p.text.trim())
            .unwrap_or_default();
        let copy = text.to_owned();
        col()
            .w(text_rail_width(w.viewport_size().width))
            .h_full()
            .flex_none()
            .bg(c.paper)
            .border_l_1()
            .border_color(c.line)
            .p_3()
            .gap_2()
            .child(
                row()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(format!("{} · {}", self.t("Tekst", "Text"), viewer.page)),
                    )
                    .when(!text.is_empty(), |r| {
                        r.child(pdf_button(
                            cx,
                            "pdf-copy-text",
                            I::Copy,
                            self.t("Kopiuj tekst", "Copy text"),
                            false,
                            c,
                            move |s, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(copy.clone()));
                                s.message = Some(
                                    s.t("Skopiowano tekst strony.", "Copied page text.").into(),
                                );
                            },
                        ))
                    }),
            )
            .child(
                div()
                    .id(("pdf-page-text", viewer.page as usize))
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .text_size(px(13.))
                    .text_color(if text.is_empty() { c.dim } else { c.ink })
                    .child(if viewer.index.is_none() {
                        self.t("Odczytywanie tekstu…", "Reading text…").to_owned()
                    } else if text.is_empty() {
                        self.t("Brak tekstu na tej stronie.", "No text on this page.")
                            .to_owned()
                    } else {
                        text.to_owned()
                    }),
            )
    }

    fn pdf_page_rows(&mut self, indices: Range<usize>, cx: &Cx) -> Vec<Div> {
        let c = self.colors();
        let Some(viewer) = &mut self.pdf_viewer else {
            return Vec::new();
        };
        for index in indices.clone() {
            let page = index as u32 + 1;
            viewer.queue(viewer.key(page, false, c), &self.pdf_render);
        }
        let viewer = self.pdf_viewer.as_ref().unwrap();
        let layout = viewer.layout.as_ref().unwrap();
        indices
            .map(|index| {
                let row = layout.rows[index];
                let dimensions = size(layout.width, layout.width * viewer.aspects[index]);
                col()
                    .w(row.width)
                    .h(row.height)
                    .pt(PAGE_GAP)
                    .items_center()
                    .child(self.pdf_page_surface(viewer, index as u32 + 1, dimensions, cx))
            })
            .collect()
    }

    fn pdf_page_surface(
        &self,
        viewer: &PdfViewer,
        page_number: u32,
        dimensions: Size<Pixels>,
        cx: &Cx,
    ) -> Div {
        let c = self.colors();
        let key = viewer.key(page_number, false, c);
        let image = viewer.cache.get(&key).or_else(|| {
            viewer
                .cache
                .iter()
                .filter(|(k, _)| k.page == key.page && k.palette == key.palette && k.width_px > 180)
                .min_by_key(|(k, _)| k.width_px.abs_diff(key.width_px))
                .map(|(_, image)| image)
        });
        let Some(image) = image else {
            return col()
                .w(dimensions.width)
                .h(dimensions.height)
                .flex_none()
                .items_center()
                .justify_center()
                .rounded_md()
                .bg(if viewer.recolor {
                    c.paper
                } else {
                    rgb(0xffffff)
                })
                .text_color(if viewer.recolor { c.dim } else { rgb(0x74747b) })
                .child(
                    viewer.errors.get(&key).cloned().unwrap_or_else(|| {
                        self.t("Renderowanie strony…", "Rendering page…").into()
                    }),
                );
        };
        let marks: Vec<_> = viewer
            .annotations
            .iter()
            .filter(|mark| mark.page == page_number)
            .map(|annotation| annotation.mark.clone())
            .collect();
        let draft_mark = viewer
            .gesture
            .as_ref()
            .filter(|(gesture_page, _)| *gesture_page == page_number)
            .and_then(|(_, gesture)| match gesture {
                Gesture::Ink(points) => Some(Mark::Ink {
                    points: points.clone(),
                }),
                Gesture::Highlight { start, end } => {
                    viewer.text_page(page_number).map(|p| Mark::Highlight {
                        rects: p.selection_rects(*start, *end),
                    })
                }
            });
        let mut matches = Vec::new();
        let mut selected = Vec::new();
        if viewer.search_open
            && let Some(text) = viewer.text_page(page_number)
        {
            let start = viewer
                .search_hits
                .partition_point(|hit| hit.page < page_number);
            let stop = viewer
                .search_hits
                .partition_point(|hit| hit.page <= page_number);
            for (i, hit) in viewer.search_hits[start..stop].iter().enumerate() {
                let rects = text.match_rects(hit.bytes.clone());
                if start + i == viewer.search_cursor {
                    selected = rects;
                } else {
                    matches.extend(rects);
                }
            }
        }

        let bounds = Rc::new(Cell::new(Bounds::default()));
        let laid_out = bounds.clone();
        let start_bounds = bounds.clone();
        let end_bounds = bounds.clone();
        let dark_page = viewer.recolor && c.paper.r < 0.3;
        let tool = if viewer.tool == Tool::Highlight
            && viewer
                .text_page(page_number)
                .is_none_or(|p| !p.has_geometry())
        {
            Tool::Read
        } else {
            viewer.tool
        };
        let overlay = canvas(
            move |bounds, _, _| laid_out.set(bounds),
            move |bounds, _, w, _| {
                w.with_content_mask(Some(ContentMask { bounds }), |w| {
                    for mark in marks.iter().chain(draft_mark.iter()) {
                        paint_mark(mark, bounds, dark_page, w);
                    }
                    for rect in &matches {
                        w.paint_quad(fill(pixel_rect(bounds, *rect), rgb(0x50c9ad).opacity(0.28)));
                    }
                    for rect in &selected {
                        w.paint_quad(fill(pixel_rect(bounds, *rect), rgb(0x21a48d).opacity(0.52)));
                    }
                });
            },
        )
        .absolute()
        .inset_0();

        div()
            .relative()
            .w(dimensions.width)
            .h(dimensions.height)
            .flex_none()
            .shadow_md()
            .child(
                img(ImageSource::Image(image.clone()))
                    .size_full()
                    .object_fit(ObjectFit::Fill),
            )
            .child(overlay)
            .when(tool != Tool::Read, |page| {
                page.cursor(if tool == Tool::Ink {
                    CursorStyle::Crosshair
                } else {
                    CursorStyle::IBeam
                })
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |s, e: &MouseDownEvent, w, cx| {
                        let Some(viewer) = &mut s.pdf_viewer else {
                            return;
                        };
                        let bounds = start_bounds.get();
                        if !bounds.contains(&e.position) {
                            return;
                        }
                        let position = normalized_point(bounds, e.position);
                        let gesture = match tool {
                            Tool::Ink => Some(Gesture::Ink(vec![position])),
                            Tool::Highlight => viewer
                                .text_page(page_number)
                                .and_then(|text| {
                                    text.glyph_at(
                                        position,
                                        true,
                                        viewer.aspects[(page_number - 1) as usize],
                                    )
                                })
                                .map(|start| Gesture::Highlight { start, end: start }),
                            Tool::Read => None,
                        };
                        if let Some(gesture) = gesture {
                            viewer.set_active_page(page_number);
                            viewer.gesture = Some((page_number, gesture));
                            s.focus.focus(w, cx);
                            cx.stop_propagation();
                            cx.notify();
                        }
                    }),
                )
                .on_mouse_move(cx.listener(move |s, e: &MouseMoveEvent, _, cx| {
                    if e.pressed_button == Some(MouseButton::Left) {
                        s.move_pdf_gesture(
                            page_number,
                            normalized_point(bounds.get(), e.position),
                            cx,
                        );
                    }
                }))
                .on_mouse_up(
                    MouseButton::Left,
                    cx.listener(move |s, e: &MouseUpEvent, w, cx| {
                        if s.has_pdf_gesture(page_number) {
                            s.move_pdf_gesture(
                                page_number,
                                normalized_point(end_bounds.get(), e.position),
                                cx,
                            );
                            s.finish_pdf_gesture(w, cx);
                        }
                    }),
                )
                .on_mouse_up_out(
                    MouseButton::Left,
                    cx.listener(move |s, _, w, cx| {
                        if s.has_pdf_gesture(page_number) {
                            s.finish_pdf_gesture(w, cx);
                        }
                    }),
                )
            })
    }

    fn has_pdf_gesture(&self, page: u32) -> bool {
        self.pdf_viewer
            .as_ref()
            .and_then(|viewer| viewer.gesture.as_ref())
            .is_some_and(|(gesture_page, _)| *gesture_page == page)
    }

    fn move_pdf_gesture(&mut self, page: u32, position: [f32; 2], cx: &mut Cx) {
        let Some(viewer) = &mut self.pdf_viewer else {
            return;
        };
        let Some((gesture_page, gesture)) = &mut viewer.gesture else {
            return;
        };
        if *gesture_page != page {
            return;
        }
        match gesture {
            Gesture::Ink(points) => {
                if points.len() < MAX_ANNOTATION_GEOMETRY
                    && points
                        .last()
                        .is_none_or(|p| (p[0] - position[0]).hypot(p[1] - position[1]) > 0.0006)
                {
                    points.push(position);
                    cx.notify();
                }
            }
            Gesture::Highlight { .. } => {
                let next = viewer
                    .text_page(page)
                    .and_then(|p| p.glyph_at(position, false, viewer.aspects[(page - 1) as usize]));
                if let Some(next) = next
                    && let Some((_, Gesture::Highlight { end, .. })) = &mut viewer.gesture
                    && next != *end
                {
                    *end = next;
                    cx.notify();
                }
            }
        }
    }
}

fn pdf_button(
    cx: &Cx,
    id: &'static str,
    symbol: I,
    tip: &'static str,
    selected: bool,
    colors: Colors,
    action: impl Fn(&mut Notebook, &mut Window, &mut Cx) + 'static,
) -> Button {
    tip_btn_plain(cx, id, icon(symbol), tip, action)
        .size(px(28.))
        .px_0()
        .text_color(if selected { colors.red } else { colors.dim })
        .when(selected, |b| b.bg(colors.peach))
        .hover(|style| style.bg(colors.wash))
}

fn normalized_point(bounds: Bounds<Pixels>, position: Point<Pixels>) -> [f32; 2] {
    [
        ((position.x - bounds.origin.x) / bounds.size.width.max(px(1.))).clamp(0.0, 1.0),
        ((position.y - bounds.origin.y) / bounds.size.height.max(px(1.))).clamp(0.0, 1.0),
    ]
}

fn pixel_point(bounds: Bounds<Pixels>, [x, y]: [f32; 2]) -> Point<Pixels> {
    bounds.origin + point(bounds.size.width * x, bounds.size.height * y)
}

fn pixel_rect(bounds: Bounds<Pixels>, [x0, y0, x1, y1]: [f32; 4]) -> Bounds<Pixels> {
    Bounds {
        origin: pixel_point(bounds, [x0, y0]),
        size: size(
            bounds.size.width * (x1 - x0),
            bounds.size.height * (y1 - y0),
        ),
    }
}

fn paint_mark(mark: &Mark, bounds: Bounds<Pixels>, dark_page: bool, w: &mut Window) {
    match mark {
        Mark::Highlight { rects } => {
            for rect in rects {
                w.paint_quad(fill(pixel_rect(bounds, *rect), rgb(0xffba26).opacity(0.36)));
            }
        }
        Mark::Ink { points } => {
            let Some(first) = points.first() else {
                return;
            };
            let width = bounds.size.width.min(bounds.size.height) * 0.0035;
            let color = rgb(if dark_page { 0x94b6ff } else { 0x2b5cc7 });
            let start = pixel_point(bounds, *first);
            if points.len() == 1 {
                w.paint_quad(gpui::quad(
                    Bounds {
                        origin: start - point(width / 2., width / 2.),
                        size: size(width, width),
                    },
                    width / 2.,
                    color,
                    px(0.),
                    color,
                    BorderStyle::Solid,
                ));
            } else {
                let mut path =
                    PathBuilder::stroke(width).with_style(PathStyle::Stroke(StrokeOptions {
                        line_width: f32::from(width),
                        line_cap: LineCap::Round,
                        line_join: LineJoin::Round,
                        ..Default::default()
                    }));
                path.move_to(start);
                for position in points.iter().skip(1) {
                    path.line_to(pixel_point(bounds, *position));
                }
                if let Ok(path) = path.build() {
                    w.paint_path(path, color);
                }
            }
        }
    }
}
