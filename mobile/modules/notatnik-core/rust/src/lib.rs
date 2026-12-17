use base64::{Engine as _, engine::general_purpose::STANDARD};
use notatnik_core::{Engine, feed};
use std::panic::catch_unwind;
use std::sync::Mutex;

// The native queues order calls, including across React reloads. Rust still
// enforces exclusive access, even if a future caller bypasses those queues.
static ENGINE: Mutex<Option<Engine>> = Mutex::new(None);
const FAILED: &str = "Could not run the notebook command. Restart the app and try again.";

fn execute(directory: &str, command: &str) -> Result<String, String> {
    let request = serde_json::from_str(command).map_err(|_| "Invalid notebook command.")?;
    let mut slot = ENGINE.lock().map_err(|_| FAILED)?;
    if slot.is_none() {
        *slot = Some(Engine::open(directory).map_err(|_| "Could not open notebook storage.")?);
    }
    let engine = slot.as_mut().ok_or(FAILED)?;
    let result = engine.execute(request).map_err(|error| error.to_string())?;
    serde_json::to_string(&result).map_err(|_| FAILED.into())
}

fn parse_feed(base64: &str, url: &str, content_type: &str) -> Result<String, String> {
    let bytes = STANDARD
        .decode(base64.trim())
        .map_err(|_| "Invalid feed data.".to_owned())?;
    let feed = feed::parse_feed(
        &bytes,
        url,
        (!content_type.is_empty()).then_some(content_type),
    )
    .map_err(|error| error.to_string())?;
    serde_json::to_string(&feed).map_err(|_| "Could not encode feed.".into())
}

fn extract_article(base64: &str, url: &str, content_type: &str) -> Result<String, String> {
    let bytes = STANDARD
        .decode(base64.trim())
        .map_err(|_| "Invalid article data.".to_owned())?;
    let article = feed::extract_article(
        &bytes,
        url,
        (!content_type.is_empty()).then_some(content_type),
    )
    .map_err(|error| error.to_string())?;
    serde_json::to_string(&article).map_err(|_| "Could not encode article.".into())
}

fn feed_article(feed_json: &str, item_id: &str) -> Result<String, String> {
    let parsed: feed::Feed =
        serde_json::from_str(feed_json).map_err(|_| "Invalid feed data.".to_owned())?;
    let article = feed::feed_article(&parsed, item_id)
        .ok_or_else(|| "Article not found in feed.".to_owned())?;
    serde_json::to_string(&article).map_err(|_| "Could not encode article.".into())
}

fn merge_article(fallback_json: &str, extracted_json: &str) -> Result<String, String> {
    let fallback: feed::Article =
        serde_json::from_str(fallback_json).map_err(|_| "Invalid fallback article.".to_owned())?;
    let extracted: feed::Article =
        serde_json::from_str(extracted_json).map_err(|_| "Invalid article data.".to_owned())?;
    let merged = feed::merge_article(fallback, extracted);
    serde_json::to_string(&merged).map_err(|_| "Could not encode article.".into())
}

#[cfg(not(target_os = "android"))]
mod apple {
    use super::*;
    use std::ffi::{CStr, CString, c_char};
    use std::ptr;

    #[repr(C)]
    pub struct NotatnikResult {
        pub value: *mut c_char,
        pub success: bool,
    }

    #[cfg(any(target_os = "ios", test))]
    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn notatnik_canvas_svg(svg: *const c_char) -> NotatnikResult {
        let png = catch_unwind(|| -> Result<String, String> {
            use resvg::{tiny_skia, usvg};
            use std::sync::{Arc, OnceLock};

            let svg = string_arg(svg)?;
            if svg.len() > 2 * 1024 * 1024 {
                return Err("Canvas SVG is too large.".into());
            }
            static FONTS: OnceLock<Arc<usvg::fontdb::Database>> = OnceLock::new();
            let fonts = FONTS.get_or_init(|| {
                let mut db = usvg::fontdb::Database::new();
                db.load_font_data(
                    include_bytes!("../../../../assets/fonts/Inter-Regular.ttf").to_vec(),
                );
                db.load_font_data(
                    include_bytes!("../../../../assets/fonts/Inter-Bold.ttf").to_vec(),
                );
                db.set_sans_serif_family("Inter");
                Arc::new(db)
            });
            let options = usvg::Options {
                fontdb: fonts.clone(),
                ..Default::default()
            };
            let tree = usvg::Tree::from_str(svg, &options).map_err(|error| error.to_string())?;
            let size = tree.size();
            let scale = (1600.0 / size.width().max(size.height())).min(2.0);
            let mut pixmap = tiny_skia::Pixmap::new(
                (size.width() * scale).ceil() as u32,
                (size.height() * scale).ceil() as u32,
            )
            .ok_or("Could not allocate canvas image.")?;
            resvg::render(
                &tree,
                tiny_skia::Transform::from_scale(scale, scale),
                &mut pixmap.as_mut(),
            );
            let png = pixmap.encode_png().map_err(|error| error.to_string())?;
            Ok(STANDARD.encode(png))
        })
        .unwrap_or_else(|_| Err("Invalid canvas SVG.".into()));
        into_result(png)
    }

    /// # Safety
    /// Both arguments must be valid NUL-terminated UTF-8 strings for the call.
    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn notatnik_execute(
        directory: *const c_char,
        command: *const c_char,
    ) -> NotatnikResult {
        let result = catch_unwind(|| {
            let directory = unsafe { CStr::from_ptr(directory) }
                .to_str()
                .map_err(|_| FAILED)?;
            let command = unsafe { CStr::from_ptr(command) }
                .to_str()
                .map_err(|_| FAILED)?;
            execute(directory, command)
        })
        .unwrap_or_else(|_| Err(FAILED.into()));
        let success = result.is_ok();
        let value = CString::new(result.unwrap_or_else(|error| error))
            .map_or(ptr::null_mut(), CString::into_raw);
        NotatnikResult { value, success }
    }

    /// # Safety
    /// Only pass a pointer returned by notatnik_execute, exactly once.
    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn notatnik_free(value: *mut c_char) {
        if !value.is_null() {
            drop(unsafe { CString::from_raw(value) });
        }
    }

    fn string_arg(ptr: *const c_char) -> Result<&'static str, String> {
        if ptr.is_null() {
            return Err("Missing argument.".into());
        }
        unsafe { CStr::from_ptr(ptr) }
            .to_str()
            .map_err(|_| "Invalid argument.".to_owned())
    }

    fn into_result(result: Result<String, String>) -> NotatnikResult {
        let success = result.is_ok();
        let value = CString::new(result.unwrap_or_else(|error| error))
            .map_or(ptr::null_mut(), CString::into_raw);
        NotatnikResult { value, success }
    }

    /// # Safety
    /// Arguments must be valid NUL-terminated UTF-8 strings for the call.
    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn notatnik_parse_feed(
        base64: *const c_char,
        url: *const c_char,
        content_type: *const c_char,
    ) -> NotatnikResult {
        let result = catch_unwind(|| {
            let base64 = string_arg(base64)?;
            let url = string_arg(url)?;
            let content_type = if content_type.is_null() {
                ""
            } else {
                string_arg(content_type)?
            };
            parse_feed(base64, url, content_type)
        })
        .unwrap_or_else(|_| Err("Could not parse feed.".into()));
        into_result(result)
    }

    /// # Safety
    /// Arguments must be valid NUL-terminated UTF-8 strings for the call.
    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn notatnik_extract_article(
        base64: *const c_char,
        url: *const c_char,
        content_type: *const c_char,
    ) -> NotatnikResult {
        let result = catch_unwind(|| {
            let base64 = string_arg(base64)?;
            let url = string_arg(url)?;
            let content_type = if content_type.is_null() {
                ""
            } else {
                string_arg(content_type)?
            };
            extract_article(base64, url, content_type)
        })
        .unwrap_or_else(|_| Err("Could not read article.".into()));
        into_result(result)
    }

    /// # Safety
    /// Arguments must be valid NUL-terminated UTF-8 strings for the call.
    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn notatnik_feed_article(
        feed_json: *const c_char,
        item_id: *const c_char,
    ) -> NotatnikResult {
        let result = catch_unwind(|| {
            let feed_json = string_arg(feed_json)?;
            let item_id = string_arg(item_id)?;
            feed_article(feed_json, item_id)
        })
        .unwrap_or_else(|_| Err("Could not read article.".into()));
        into_result(result)
    }

    /// # Safety
    /// Arguments must be valid NUL-terminated UTF-8 strings for the call.
    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn notatnik_merge_article(
        fallback_json: *const c_char,
        extracted_json: *const c_char,
    ) -> NotatnikResult {
        let result = catch_unwind(|| {
            let fallback_json = string_arg(fallback_json)?;
            let extracted_json = string_arg(extracted_json)?;
            merge_article(fallback_json, extracted_json)
        })
        .unwrap_or_else(|_| Err("Could not read article.".into()));
        into_result(result)
    }
}

#[cfg(any(target_os = "android", test))]
mod android {
    use super::*;
    use jni::JNIEnv;
    use jni::objects::{JObject, JString};
    use jni::sys::jstring;

    #[unsafe(no_mangle)]
    pub extern "system" fn Java_pl_notatnik_core_NotatnikCoreModule_executeNative(
        mut env: JNIEnv,
        _module: JObject,
        directory: JString,
        command: JString,
    ) -> jstring {
        // JNI strings use modified UTF-8, not the UTF-8 of the Apple ABI.
        let result = catch_unwind(std::panic::AssertUnwindSafe(|| {
            let directory: String = env.get_string(&directory).map_err(|_| FAILED)?.into();
            let command: String = env.get_string(&command).map_err(|_| FAILED)?.into();
            let json = execute(&directory, &command)?;
            env.new_string(json).map_err(|_| String::from(FAILED))
        }))
        .unwrap_or_else(|_| Err(FAILED.into()));
        match result {
            Ok(response) => response.into_raw(),
            Err(message) => {
                if !env.exception_check().unwrap_or(true) {
                    let _ = env.throw_new("java/lang/IllegalStateException", message);
                }
                std::ptr::null_mut()
            }
        }
    }

    fn jni_strings(env: &mut JNIEnv, values: &[&JString]) -> Result<Vec<String>, String> {
        values
            .iter()
            .map(|value| {
                env.get_string(value)
                    .map(Into::into)
                    .map_err(|_| FAILED.to_owned())
            })
            .collect()
    }

    fn jni_result(env: &mut JNIEnv, result: Result<String, String>) -> jstring {
        match result {
            Ok(response) => env
                .new_string(response)
                .map(|value| value.into_raw())
                .unwrap_or(std::ptr::null_mut()),
            Err(message) => {
                if !env.exception_check().unwrap_or(true) {
                    let _ = env.throw_new("java/lang/IllegalStateException", message);
                }
                std::ptr::null_mut()
            }
        }
    }

    #[unsafe(no_mangle)]
    pub extern "system" fn Java_pl_notatnik_core_NotatnikCoreModule_parseFeedNative(
        mut env: JNIEnv,
        _module: JObject,
        base64: JString,
        url: JString,
        content_type: JString,
    ) -> jstring {
        let result = catch_unwind(std::panic::AssertUnwindSafe(|| {
            let values = jni_strings(&mut env, &[&base64, &url, &content_type])?;
            parse_feed(&values[0], &values[1], &values[2])
        }))
        .unwrap_or_else(|_| Err("Could not parse feed.".into()));
        jni_result(&mut env, result)
    }

    #[unsafe(no_mangle)]
    pub extern "system" fn Java_pl_notatnik_core_NotatnikCoreModule_extractArticleNative(
        mut env: JNIEnv,
        _module: JObject,
        base64: JString,
        url: JString,
        content_type: JString,
    ) -> jstring {
        let result = catch_unwind(std::panic::AssertUnwindSafe(|| {
            let values = jni_strings(&mut env, &[&base64, &url, &content_type])?;
            extract_article(&values[0], &values[1], &values[2])
        }))
        .unwrap_or_else(|_| Err("Could not read article.".into()));
        jni_result(&mut env, result)
    }

    #[unsafe(no_mangle)]
    pub extern "system" fn Java_pl_notatnik_core_NotatnikCoreModule_feedArticleNative(
        mut env: JNIEnv,
        _module: JObject,
        feed_json: JString,
        item_id: JString,
    ) -> jstring {
        let result = catch_unwind(std::panic::AssertUnwindSafe(|| {
            let values = jni_strings(&mut env, &[&feed_json, &item_id])?;
            feed_article(&values[0], &values[1])
        }))
        .unwrap_or_else(|_| Err("Could not read article.".into()));
        jni_result(&mut env, result)
    }

    #[unsafe(no_mangle)]
    pub extern "system" fn Java_pl_notatnik_core_NotatnikCoreModule_mergeArticleNative(
        mut env: JNIEnv,
        _module: JObject,
        fallback_json: JString,
        extracted_json: JString,
    ) -> jstring {
        let result = catch_unwind(std::panic::AssertUnwindSafe(|| {
            let values = jni_strings(&mut env, &[&fallback_json, &extracted_json])?;
            merge_article(&values[0], &values[1])
        }))
        .unwrap_or_else(|_| Err("Could not read article.".into()));
        jni_result(&mut env, result)
    }
}

#[cfg(all(test, not(target_os = "android")))]
mod tests {
    use super::apple::*;
    use base64::Engine as _;
    use std::ffi::{CStr, CString};

    fn call(directory: &CStr, command: &CStr) -> Result<String, String> {
        let result = unsafe { notatnik_execute(directory.as_ptr(), command.as_ptr()) };
        assert!(!result.value.is_null());
        let text = unsafe { CStr::from_ptr(result.value) }
            .to_str()
            .unwrap()
            .to_owned();
        unsafe { notatnik_free(result.value) };
        if result.success { Ok(text) } else { Err(text) }
    }

    #[test]
    fn malformed_json_rejects_without_echoing_input() {
        let message = call(c"", c"{\"password\":\"private\"").unwrap_err();
        assert!(!message.contains("private"));
    }

    #[test]
    fn sheet_formula_svg_rasterizes_to_png() {
        let svg = std::ffi::CString::new(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"40\" height=\"20\"><path d=\"M1 1H39V19H1Z\"/></svg>",
        ).unwrap();
        let result = unsafe { super::apple::notatnik_canvas_svg(svg.as_ptr()) };
        let response = unsafe { std::ffi::CStr::from_ptr(result.value) }
            .to_str()
            .unwrap();
        let png = base64::Engine::decode(&base64::engine::general_purpose::STANDARD, response);
        unsafe { super::apple::notatnik_free(result.value) };
        assert!(result.success);
        let png = png.unwrap();
        assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
        assert_eq!(&png[16..24], &[0, 0, 0, 80, 0, 0, 0, 40]);
    }

    #[test]
    fn feed_ffi_parses_and_returns_json() {
        let feed = base64::engine::general_purpose::STANDARD.encode(
            br#"<rss version="2.0"><channel><title>Kanal</title><link>https://example.com/</link><item><title>Wpis</title><link>https://example.com/1</link><description>Zajawka</description></item></channel></rss>"#,
        );
        let feed = CString::new(feed).unwrap();
        let result = unsafe {
            notatnik_parse_feed(
                feed.as_ptr(),
                c"https://example.com/feed.xml".as_ptr(),
                c"".as_ptr(),
            )
        };
        assert!(result.success);
        let json = unsafe { CStr::from_ptr(result.value) }
            .to_str()
            .unwrap()
            .to_owned();
        unsafe { notatnik_free(result.value) };
        let value: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(value["title"], "Kanal");
        assert_eq!(value["items"][0]["title"], "Wpis");
    }

    #[test]
    fn round_trip_against_core() {
        let temporary = tempfile::tempdir().unwrap();
        let dir = CString::new(temporary.path().to_str().unwrap()).unwrap();
        let command =
            CString::new(r##"{"op":"createBook","name":"Łódź 🌿","color":"#5b83cd"}"##).unwrap();
        call(&dir, &command).unwrap();
        assert!(call(&dir, cr#"{"op":"unknown"}"#).is_err());
        let json = call(&dir, cr#"{"op":"snapshot"}"#).unwrap();
        let snapshot: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(snapshot["books"][1]["name"], "Łódź 🌿");
    }
}
