//! Kotlin's side of the bridge: `com.loomis.mobile.core.Native` and its `Host`.
#![allow(
    unsafe_code,
    reason = "the JVM finds native methods by their exported names"
)]
use std::{
    path::PathBuf,
    sync::{Arc, OnceLock},
};

use jni::{
    Env, EnvUnowned, JValue, JavaVM,
    errors::{Result, ThrowRuntimeExAndDefault},
    jni_sig, jni_str,
    objects::{Global, JByteArray, JObject, JString},
    sys::jlong,
};

use crate::{App, GoogleSheet, Host, NoAnswer};

static APP: OnceLock<App> = OnceLock::new();

struct Kotlin(Global<JObject<'static>>);

impl Kotlin {
    /// Runs `act` on this thread's JVM environment; `None` when the call failed, in which case
    /// there is nobody left to tell.
    fn with<T>(&self, act: impl FnOnce(&mut Env, &JObject) -> Result<T>) -> Option<T> {
        JavaVM::singleton()
            .and_then(|vm| vm.attach_current_thread(|env| act(env, self.0.as_obj())))
            .ok()
    }
}

fn optional_text(env: &mut Env, text: JObject) -> Result<Option<String>> {
    if text.is_null() {
        return Ok(None);
    }
    let text = env.cast_local::<JString>(text)?;
    text.try_to_string(env).map(Some)
}

impl Host for Kotlin {
    fn reply(&self, id: i64, reply: &[u8]) {
        self.with(|env, host| {
            let bytes = env.byte_array_from_slice(reply)?;
            let args = [JValue::Long(id), JValue::Object(&bytes)];
            env.call_method(host, jni_str!("reply"), jni_sig!("(J[B)V"), &args)?;
            Ok(())
        });
    }

    fn event(&self, event: &[u8]) {
        self.with(|env, host| {
            let bytes = env.byte_array_from_slice(event)?;
            let args = [JValue::Object(&bytes)];
            env.call_method(host, jni_str!("event"), jni_sig!("([B)V"), &args)?;
            Ok(())
        });
    }

    fn browse(&self, url: &str) -> bool {
        self.with(|env, host| {
            let url = env.new_string(url)?;
            let args = [JValue::Object(&url)];
            let sig = jni_sig!("(Ljava/lang/String;)V");
            env.call_method(host, jni_str!("browse"), sig, &args)?;
            Ok(())
        })
        .is_some()
    }

    /// Kotlin gives the statement, nothing where it cannot show the sheet, and an empty text when
    /// the person closed it.
    fn google_sheet(&self, client_id: &str, nonce: &str) -> GoogleSheet {
        let said = self.with(|env, host| {
            let client_id = env.new_string(client_id)?;
            let nonce = env.new_string(nonce)?;
            let args = [JValue::Object(&client_id), JValue::Object(&nonce)];
            let sig = jni_sig!("(Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;");
            let said = env.call_method(host, jni_str!("googleSheet"), sig, &args)?;
            optional_text(env, said.l()?)
        });
        match said.flatten() {
            None => GoogleSheet::Unavailable,
            Some(statement) if statement.is_empty() => GoogleSheet::Closed,
            Some(statement) => GoogleSheet::Statement(statement),
        }
    }

    fn secret(&self, key: &str) -> std::result::Result<Option<String>, NoAnswer> {
        self.with(|env, host| {
            let key = env.new_string(key)?;
            let args = [JValue::Object(&key)];
            let sig = jni_sig!("(Ljava/lang/String;)Ljava/lang/String;");
            let found = env.call_method(host, jni_str!("secret"), sig, &args)?.l()?;
            optional_text(env, found)
        })
        .ok_or(NoAnswer)
    }

    fn keep(&self, key: &str, value: Option<&str>) -> bool {
        self.with(|env, host| {
            let key = env.new_string(key)?;
            let value = match value {
                Some(value) => env.new_string(value)?.into(),
                None => JObject::null(),
            };
            let args = [JValue::Object(&key), JValue::Object(&value)];
            let sig = jni_sig!("(Ljava/lang/String;Ljava/lang/String;)V");
            env.call_method(host, jni_str!("keep"), sig, &args)?;
            Ok(())
        })
        .is_some()
    }
}

/// `Native.open`: once per process; later ones change nothing.
#[unsafe(no_mangle)]
pub(crate) extern "system" fn Java_com_loomis_mobile_core_Native_open<'local>(
    mut env: EnvUnowned<'local>,
    _this: JObject<'local>,
    dir: JString<'local>,
    device: JString<'local>,
    host: JObject<'local>,
) {
    env.with_env(|env| -> Result<()> {
        if APP.get().is_some() {
            return Ok(());
        }
        let dir = PathBuf::from(dir.try_to_string(env)?);
        let device = device.try_to_string(env)?;
        let host = Arc::new(Kotlin(env.new_global_ref(host)?));
        match App::open(dir, device, host) {
            Ok(app) => {
                if let Some(updates) = client::Updates::new() {
                    app.follow_updates(updates.for_phones());
                }
                let _ = APP.set(app);
                Ok(())
            }
            Err(error) => {
                let text = jni::strings::JNIString::new(error);
                env.throw_new(jni_str!("java/lang/IllegalStateException"), &text)
            }
        }
    })
    .resolve::<ThrowRuntimeExAndDefault>();
}

/// `Native.call`: returns at once; the answer goes to `Host.reply`.
#[unsafe(no_mangle)]
pub(crate) extern "system" fn Java_com_loomis_mobile_core_Native_call<'local>(
    mut env: EnvUnowned<'local>,
    _this: JObject<'local>,
    id: jlong,
    call: JByteArray<'local>,
) {
    env.with_env(|env| -> Result<()> {
        let call = env.convert_byte_array(&call)?;
        if let Some(app) = APP.get() {
            app.call(id, &call);
        }
        Ok(())
    })
    .resolve::<ThrowRuntimeExAndDefault>();
}
