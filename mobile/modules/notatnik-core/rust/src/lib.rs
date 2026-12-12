use notatnik_core::Engine;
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
}

#[cfg(all(test, not(target_os = "android")))]
mod tests {
    use super::apple::*;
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
