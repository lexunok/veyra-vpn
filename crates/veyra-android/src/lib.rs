//! JNI boundary. The platform owns file I/O, Rust owns validation and TOML.
use jni::{
    JNIEnv,
    objects::{JObject, JString},
    sys::jstring,
};
use veyra_core::Profile;

fn respond(env: &mut JNIEnv, result: Result<String, &'static str>) -> jstring {
    match result {
        Ok(value) => env
            .new_string(value)
            .map(|s| s.into_raw())
            .unwrap_or_default(),
        Err(reason) => {
            let _ = env.throw_new("java/lang/IllegalArgumentException", reason);
            std::ptr::null_mut()
        }
    }
}
fn read(env: &mut JNIEnv, s: &JString) -> Result<String, &'static str> {
    env.get_string(s)
        .map(Into::into)
        .map_err(|_| "Не удалось прочитать строку.")
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_veyra_vpn_Core_encode(
    mut env: JNIEnv,
    _: JObject,
    address: JString,
    location: JString,
) -> jstring {
    let result = (|| {
        Profile {
            endpoint: read(&mut env, &address)?,
            location: read(&mut env, &location)?,
        }
        .encode()
    })();
    respond(&mut env, result)
}
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_veyra_vpn_Core_decode(
    mut env: JNIEnv,
    _: JObject,
    raw: JString,
) -> jstring {
    // Neither field permits a newline, so a single separator is unambiguous.
    let result = read(&mut env, &raw)
        .and_then(|s| Profile::parse(&s))
        .map(|p| format!("{}\n{}", p.endpoint, p.location));
    respond(&mut env, result)
}
