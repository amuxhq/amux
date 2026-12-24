//! A frame of a video, read by the system through Kotlin's `Stills`.

use std::sync::{Arc, OnceLock};

use gui::paint::{Data, Pixels};
use jni::objects::{GlobalRef, JByteArray, JIntArray};
use jni::{JNIEnv, JavaVM};

/// The app's own classes are found only on a thread Java began.
static STILLS: OnceLock<(JavaVM, GlobalRef)> = OnceLock::new();

/// Called from Java's thread, before any video is read.
pub fn found(env: &mut JNIEnv) {
    if STILLS.get().is_none() {
        let class = env.find_class("sh/amux/drawn/Stills").expect("it is ours");
        let class = env.new_global_ref(class).expect("room");
        let _ = STILLS.set((env.get_java_vm().expect("there is one"), class));
    }
}

/// One of a video's frames, with no side longer than this, and how many
/// seconds the video lasts. It takes a while; from any thread.
pub fn still(bytes: &[u8], longest: u32) -> Option<(Arc<Pixels>, f64)> {
    let (vm, class) = STILLS.get()?;
    let mut env = vm.attach_current_thread().ok()?;
    let read = read(&mut env, class, bytes, longest);
    if read.is_none() {
        // What the system could not read is no video to it.
        let _ = env.exception_clear();
    }
    read
}

fn read(
    env: &mut JNIEnv,
    class: &GlobalRef,
    bytes: &[u8],
    longest: u32,
) -> Option<(Arc<Pixels>, f64)> {
    let bytes = env.byte_array_from_slice(bytes).ok()?;
    let size = env.new_int_array(3).ok()?;
    let with = [(&bytes).into(), (longest as i32).into(), (&size).into()];
    let colours = env.call_static_method(class, "read", "([BI[I)[B", &with);
    let colours: JByteArray = colours.ok()?.l().ok()?.into();
    if colours.is_null() {
        return None;
    }
    let [width, height, millis] = three(env, &size)?;
    let colours = env.convert_byte_array(colours).ok()?;
    let pixels = Pixels::new(width as u32, height as u32, Data::Colour(colours));
    Some((pixels, f64::from(millis) / 1000.0))
}

fn three(env: &mut JNIEnv, from: &JIntArray) -> Option<[i32; 3]> {
    let mut all = [0; 3];
    env.get_int_array_region(from, 0, &mut all).ok()?;
    Some(all)
}
