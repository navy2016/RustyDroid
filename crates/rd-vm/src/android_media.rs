//! `android.media` audio surface for headless runs: `SoundPool`,
//! `AudioAttributes` (+ `Builder`s) and their constants.
//!
//! Audio is silent: the VM never opens host audio devices.
//!
//! - `AudioManager.getDevices` reports no hardware by default. With virtual
//!   devices enabled it exposes the simulated microphone and speaker.
//! - `SoundPool.load*` hands out increasing, non-zero sound ids (what the app
//!   stores and later passes to `play`), and queues an
//!   `OnLoadCompleteListener.onLoadComplete(pool, id, 0)` callback. The queue
//!   is drained on the main Looper (`drain_looper`), as Android delivers it
//!   asynchronously; the listener is read at delivery time, so one set after
//!   `load` still receives the callback.
//! - `SoundPool.play` accepts the request and returns a positive stream id
//!   (the app's "is playing" state stays consistent); no samples are produced.
//! - `pause`/`resume`/`stop`/`setVolume`/`setRate`/`setLoop`/`release` are
//!   accepted and do nothing. Result: the app runs, and its audio is silent.
//! - `AudioAttributes.Builder` stores usage/content type/flags, so the app's
//!   own reads of `getUsage()`/`getContentType()` round-trip correctly.
//!
//! The constant values mirror AOSP `AudioAttributes` / `AudioManager`.

use crate::engine::Engine;
use crate::err::{put_field_result, VmExit};
use crate::heap::{ElemKind, ObjRef};
use crate::value::Value;

const AUDIO_MANAGER: &str = "Landroid/media/AudioManager;";
pub(crate) const DEVICE: &str = "Landroid/media/AudioDeviceInfo;";
const DEVICES: &str = "[Landroid/media/AudioDeviceInfo;";
const GET_DEVICES: &str = "(I)[Landroid/media/AudioDeviceInfo;";
const INPUTS: i32 = 1;
const OUTPUTS: i32 = 2;
const MIC: i32 = 15;
const SPEAKER: i32 = 2;
const GET_PROPERTY: &str = "(Ljava/lang/String;)Ljava/lang/String;";
const SAMPLE_RATE: &str = "android.media.property.OUTPUT_SAMPLE_RATE";
const FRAMES: &str = "android.media.property.OUTPUT_FRAMES_PER_BUFFER";
pub(crate) const SOUND_POOL: &str = "Landroid/media/SoundPool;";
pub(crate) const SOUND_POOL_BUILDER: &str = "Landroid/media/SoundPool$Builder;";
pub(crate) const AUDIO_ATTRIBUTES: &str = "Landroid/media/AudioAttributes;";
pub(crate) const AUDIO_ATTRIBUTES_BUILDER: &str = "Landroid/media/AudioAttributes$Builder;";

/// Instance field holding the app's `OnLoadCompleteListener` (a DEX object).
const ON_LOAD_LISTENER: &str = "rd_on_load_listener";
const ON_LOAD_COMPLETE_SIG: &str = "(Landroid/media/SoundPool;II)V";

/// A finished `SoundPool.load*`, waiting for the Looper to deliver it.
/// Kept in `Engine::pending_sound_loads`, which is a GC root.
#[derive(Debug, Clone, Copy)]
pub(crate) struct PendingSoundLoad {
    pub pool: ObjRef,
    pub sample_id: i32,
    /// 0 = success (the only status the headless loader reports).
    pub status: i32,
}

/// Delivers queued load completions in FIFO order. Returns how many callbacks
/// ran; a pool whose listener is unset (or a non-listener value) is skipped.
pub(crate) fn deliver_load_completions(vm: &mut Engine) -> Result<usize, VmExit> {
    let pending = std::mem::take(&mut vm.pending_sound_loads);
    let mut delivered = 0usize;
    for p in pending {
        let Ok(Value::Obj(listener)) = vm.heap.get_field(p.pool, ON_LOAD_LISTENER) else {
            continue;
        };
        vm.invoke_instance(
            listener,
            "onLoadComplete",
            ON_LOAD_COMPLETE_SIG,
            &[
                Value::Obj(p.pool),
                Value::Int(p.sample_id),
                Value::Int(p.status),
            ],
        )?;
        delivered += 1;
    }
    Ok(delivered)
}

// The SDK exposes type constants even when no hardware is connected.
pub(crate) fn device_types(sdk: u32) -> impl Iterator<Item = (&'static str, i32)> {
    const TYPES: &[(&str, i32, u32)] = &[
        ("TYPE_UNKNOWN", 0, 23),
        ("TYPE_BUILTIN_EARPIECE", 1, 23),
        ("TYPE_BUILTIN_SPEAKER", SPEAKER, 23),
        ("TYPE_WIRED_HEADSET", 3, 23),
        ("TYPE_WIRED_HEADPHONES", 4, 23),
        ("TYPE_LINE_ANALOG", 5, 23),
        ("TYPE_LINE_DIGITAL", 6, 23),
        ("TYPE_BLUETOOTH_SCO", 7, 23),
        ("TYPE_BLUETOOTH_A2DP", 8, 23),
        ("TYPE_HDMI", 9, 23),
        ("TYPE_HDMI_ARC", 10, 23),
        ("TYPE_USB_DEVICE", 11, 23),
        ("TYPE_USB_ACCESSORY", 12, 23),
        ("TYPE_DOCK", 13, 23),
        ("TYPE_FM", 14, 23),
        ("TYPE_BUILTIN_MIC", MIC, 23),
        ("TYPE_FM_TUNER", 16, 23),
        ("TYPE_TV_TUNER", 17, 23),
        ("TYPE_TELEPHONY", 18, 23),
        ("TYPE_AUX_LINE", 19, 23),
        ("TYPE_IP", 20, 23),
        ("TYPE_BUS", 21, 23),
        ("TYPE_USB_HEADSET", 22, 26),
        ("TYPE_HEARING_AID", 23, 28),
        ("TYPE_BUILTIN_SPEAKER_SAFE", 24, 30),
        ("TYPE_REMOTE_SUBMIX", 25, 31),
        ("TYPE_BLE_HEADSET", 26, 31),
        ("TYPE_BLE_SPEAKER", 27, 31),
        ("TYPE_HDMI_EARC", 29, 31),
        ("TYPE_BLE_BROADCAST", 30, 33),
        ("TYPE_DOCK_ANALOG", 31, 34),
        ("TYPE_MULTICHANNEL_GROUP", 32, 36),
        ("TYPE_BLE_HEARING_AID", 33, 37),
        ("TYPE_BLE_CENTRAL", 34, 37),
        ("TYPE_BLE_CENTRAL_BROADCAST", 35, 37),
    ];
    TYPES
        .iter()
        .filter(move |(_, _, since)| *since <= sdk)
        .map(|&(name, value, _)| (name, value))
}

/// Static constants of the media classes modeled here.
pub(crate) fn host_static(
    vm: &mut Engine,
    owner: &str,
    field: &str,
) -> Result<Option<Value>, VmExit> {
    let v = match (owner, field) {
        (AUDIO_MANAGER, "PROPERTY_OUTPUT_SAMPLE_RATE" | "PROPERTY_OUTPUT_FRAMES_PER_BUFFER") => {
            let key = match field {
                "PROPERTY_OUTPUT_SAMPLE_RATE" => SAMPLE_RATE,
                _ => FRAMES,
            };
            return Ok(Some(Value::Obj(vm.heap.alloc_string(key.into())?)));
        }
        (AUDIO_ATTRIBUTES, "USAGE_UNKNOWN") => 0,
        (AUDIO_ATTRIBUTES, "USAGE_MEDIA") => 1,
        (AUDIO_ATTRIBUTES, "USAGE_VOICE_COMMUNICATION") => 2,
        (AUDIO_ATTRIBUTES, "USAGE_VOICE_COMMUNICATION_SIGNALLING") => 3,
        (AUDIO_ATTRIBUTES, "USAGE_ALARM") => 4,
        (AUDIO_ATTRIBUTES, "USAGE_NOTIFICATION") => 5,
        (AUDIO_ATTRIBUTES, "USAGE_NOTIFICATION_RINGTONE") => 6,
        (AUDIO_ATTRIBUTES, "USAGE_NOTIFICATION_COMMUNICATION_REQUEST") => 7,
        (AUDIO_ATTRIBUTES, "USAGE_NOTIFICATION_COMMUNICATION_INSTANT") => 8,
        (AUDIO_ATTRIBUTES, "USAGE_NOTIFICATION_COMMUNICATION_DELAYED") => 9,
        (AUDIO_ATTRIBUTES, "USAGE_NOTIFICATION_EVENT") => 10,
        (AUDIO_ATTRIBUTES, "USAGE_ASSISTANCE_ACCESSIBILITY") => 11,
        (AUDIO_ATTRIBUTES, "USAGE_ASSISTANCE_NAVIGATION_GUIDANCE") => 12,
        (AUDIO_ATTRIBUTES, "USAGE_ASSISTANCE_SONIFICATION") => 13,
        (AUDIO_ATTRIBUTES, "USAGE_GAME") => 14,
        (AUDIO_ATTRIBUTES, "USAGE_ASSISTANT") => 16,
        (AUDIO_ATTRIBUTES, "CONTENT_TYPE_UNKNOWN") => 0,
        (AUDIO_ATTRIBUTES, "CONTENT_TYPE_SPEECH") => 1,
        (AUDIO_ATTRIBUTES, "CONTENT_TYPE_MUSIC") => 2,
        (AUDIO_ATTRIBUTES, "CONTENT_TYPE_MOVIE") => 3,
        (AUDIO_ATTRIBUTES, "CONTENT_TYPE_SONIFICATION") => 4,
        (AUDIO_ATTRIBUTES, "FLAG_AUDIBILITY_ENFORCED") => 0x1,
        (AUDIO_ATTRIBUTES, "FLAG_HW_AV_SYNC") => 0x10,
        (AUDIO_ATTRIBUTES, "FLAG_LOW_LATENCY") => 0x100,
        (AUDIO_MANAGER, "GET_DEVICES_INPUTS") => INPUTS,
        (AUDIO_MANAGER, "GET_DEVICES_OUTPUTS") => OUTPUTS,
        (AUDIO_MANAGER, "GET_DEVICES_ALL") => INPUTS | OUTPUTS,
        (DEVICE, _) => {
            return Ok(device_types(vm.runtime_sdk)
                .find(|(name, _)| *name == field)
                .map(|(_, value)| Value::Int(value)));
        }
        (AUDIO_MANAGER, "STREAM_VOICE_CALL") => 0,
        (AUDIO_MANAGER, "STREAM_SYSTEM") => 1,
        (AUDIO_MANAGER, "STREAM_RING") => 2,
        (AUDIO_MANAGER, "STREAM_MUSIC") => 3,
        (AUDIO_MANAGER, "STREAM_ALARM") => 4,
        (AUDIO_MANAGER, "STREAM_NOTIFICATION") => 5,
        _ => return Ok(None),
    };
    Ok(Some(Value::Int(v)))
}

fn field_int(vm: &Engine, obj: ObjRef, field: &str) -> i32 {
    vm.heap
        .get_field(obj, field)
        .ok()
        .and_then(|v| v.as_int().ok())
        .unwrap_or(0)
}

fn set_int(vm: &mut Engine, obj: ObjRef, field: &str, v: i32) -> Result<(), VmExit> {
    put_field_result(vm.heap.put_field(obj, field, Value::Int(v)))
}

fn arg_int(args: &[Value], i: usize) -> i32 {
    args.get(i).and_then(|v| v.as_int().ok()).unwrap_or(0)
}

fn audio_devices(vm: &mut Engine, flags: i32) -> Result<Value, VmExit> {
    #[cfg(feature = "virtual-devices")]
    let enabled = crate::m10::dispatch_enabled(vm, AUDIO_MANAGER);
    #[cfg(not(feature = "virtual-devices"))]
    let enabled = false;
    let mut devices = Vec::new();
    for (mask, kind) in [(INPUTS, MIC), (OUTPUTS, SPEAKER)] {
        if enabled && flags & mask != 0 {
            let device = vm.heap.alloc_instance(DEVICE.into(), vec![])?;
            set_int(vm, device, "rd_audio_type", kind)?;
            devices.push(Value::Obj(device));
        }
    }
    crate::arrays::new_array(vm, DEVICES, ElemKind::Obj, devices)
}

fn device_info(
    vm: &mut Engine,
    device: ObjRef,
    name: &str,
    sig: &str,
) -> Result<Option<Value>, VmExit> {
    let kind = field_int(vm, device, "rd_audio_type");
    if !matches!(kind, MIC | SPEAKER) {
        return Ok(None);
    }
    let input = kind == MIC;
    let result = match (name, sig) {
        ("getId", "()I") => Value::Int(if input { 1 } else { 2 }),
        ("getType", "()I") => Value::Int(kind),
        ("isSource", "()Z") => Value::Int(i32::from(input)),
        ("isSink", "()Z") => Value::Int(i32::from(!input)),
        ("getProductName", "()Ljava/lang/CharSequence;") => {
            let label = if input {
                "Virtual microphone"
            } else {
                "Virtual speaker"
            };
            Value::Obj(vm.heap.alloc_string(label.into())?)
        }
        ("getAddress", "()Ljava/lang/String;") => Value::Obj(vm.heap.alloc_string("".into())?),
        ("getSampleRates" | "getChannelCounts" | "getEncodings" | "getChannelMasks", "()[I") => {
            let values = match name {
                "getSampleRates" => vec![44_100, 48_000],
                "getChannelCounts" => vec![if input { 1 } else { 2 }],
                "getChannelMasks" => vec![if input { 16 } else { 12 }],
                _ => vec![2], // AudioFormat.ENCODING_PCM_16BIT
            };
            let items = values.into_iter().map(Value::Int).collect();
            crate::arrays::new_array(vm, "[I", ElemKind::Int, items)?
        }
        _ => return Ok(None),
    };
    Ok(Some(result))
}

/// Instance methods of the modeled classes. `Ok(None)` = not ours.
pub(crate) fn instance(
    vm: &mut Engine,
    recv_class: &str,
    name: &str,
    sig: &str,
    recv: ObjRef,
    args: &[Value],
) -> Result<Option<Value>, VmExit> {
    match recv_class {
        AUDIO_MANAGER if name == "getDevices" && sig == GET_DEVICES => {
            let [flags] = args else {
                return Ok(None);
            };
            audio_devices(vm, flags.as_int()?).map(Some)
        }
        DEVICE => device_info(vm, recv, name, sig),
        AUDIO_MANAGER if name == "getProperty" && sig == GET_PROPERTY => {
            let Some(Value::Obj(key)) = args.first() else {
                return Ok(Some(Value::Null));
            };
            // Same virtual output rate as AudioTrack, with a 4 ms mixer period.
            let output = match vm.heap.as_str(*key)? {
                SAMPLE_RATE => "48000",
                FRAMES => "192",
                _ => return Ok(Some(Value::Null)),
            };
            Ok(Some(Value::Obj(vm.heap.alloc_string(output.into())?)))
        }
        SOUND_POOL => sound_pool(vm, name, sig, recv, args),
        SOUND_POOL_BUILDER => sound_pool_builder(vm, name, sig, recv, args),
        AUDIO_ATTRIBUTES => audio_attributes(vm, name, sig, recv),
        AUDIO_ATTRIBUTES_BUILDER => audio_attributes_builder(vm, name, sig, recv, args),
        _ => Ok(None),
    }
}

fn sound_pool(
    vm: &mut Engine,
    name: &str,
    sig: &str,
    recv: ObjRef,
    args: &[Value],
) -> Result<Option<Value>, VmExit> {
    let v = match (name, sig) {
        ("<init>", "(III)V") => {
            set_int(vm, recv, "rd_max_streams", arg_int(args, 0).max(1))?;
            set_int(vm, recv, "rd_next_sound", 1)?;
            set_int(vm, recv, "rd_next_stream", 1)?;
            Value::Null
        }
        ("load", _)
            if sig.starts_with("(Landroid/content/Context;I")
                || sig.starts_with("(Ljava/io/FileDescriptor;")
                || sig.starts_with("(Landroid/content/res/AssetFileDescriptor;")
                || sig.starts_with("(Ljava/lang/String;") =>
        {
            let id = field_int(vm, recv, "rd_next_sound").max(1);
            set_int(vm, recv, "rd_next_sound", id + 1)?;
            vm.pending_sound_loads.push(PendingSoundLoad {
                pool: recv,
                sample_id: id,
                status: 0,
            });
            Value::Int(id)
        }
        ("play", "(IFFIIF)I") => {
            // Positive stream id: the app's playing state stays consistent.
            // Silent: no audio device, nothing is rendered.
            let sid = field_int(vm, recv, "rd_next_stream").max(1);
            set_int(vm, recv, "rd_next_stream", sid + 1)?;
            Value::Int(sid)
        }
        ("unload", "(I)Z") => Value::Int(1),
        ("pause", "(I)V")
        | ("resume", "(I)V")
        | ("stop", "(I)V")
        | ("autoPause", "()V")
        | ("autoResume", "()V")
        | ("release", "()V") => Value::Null,
        ("setVolume", "(IFF)V") | ("setLoop", "(II)V") | ("setPriority", "(II)V") => Value::Null,
        ("setRate", "(IF)V") => Value::Null,
        ("setOnLoadCompleteListener", _) => {
            let listener = args.first().cloned().unwrap_or(Value::Null);
            put_field_result(vm.heap.put_field(recv, ON_LOAD_LISTENER, listener))?;
            Value::Null
        }
        _ => return Ok(None),
    };
    Ok(Some(v))
}

fn sound_pool_builder(
    vm: &mut Engine,
    name: &str,
    sig: &str,
    recv: ObjRef,
    args: &[Value],
) -> Result<Option<Value>, VmExit> {
    let v = match (name, sig) {
        ("<init>", "()V") => {
            set_int(vm, recv, "rd_max_streams", 1)?;
            Value::Null
        }
        ("setMaxStreams", "(I)Landroid/media/SoundPool$Builder;") => {
            set_int(vm, recv, "rd_max_streams", arg_int(args, 0).max(1))?;
            Value::Obj(recv)
        }
        (
            "setAudioAttributes",
            "(Landroid/media/AudioAttributes;)Landroid/media/SoundPool$Builder;",
        ) => {
            if let Some(Value::Obj(attrs)) = args.first() {
                put_field_result(vm.heap.put_field(recv, "rd_attributes", Value::Obj(*attrs)))?;
            }
            Value::Obj(recv)
        }
        ("build", "()Landroid/media/SoundPool;") => {
            let pool = vm.new_object(SOUND_POOL)?;
            let max = field_int(vm, recv, "rd_max_streams").max(1);
            vm.invoke_instance(
                pool,
                "<init>",
                "(III)V",
                &[Value::Int(max), Value::Int(3), Value::Int(0)],
            )?;
            Value::Obj(pool)
        }
        _ => return Ok(None),
    };
    Ok(Some(v))
}

fn audio_attributes(
    vm: &mut Engine,
    name: &str,
    sig: &str,
    recv: ObjRef,
) -> Result<Option<Value>, VmExit> {
    let v = match (name, sig) {
        ("getUsage", "()I") => Value::Int(field_int(vm, recv, "rd_usage")),
        ("getContentType", "()I") => Value::Int(field_int(vm, recv, "rd_content_type")),
        ("getFlags", "()I") => Value::Int(field_int(vm, recv, "rd_flags")),
        ("getVolumeControlStream", "()I") => {
            // AOSP: STREAM_MUSIC for media/game/unknown usages, STREAM_ALARM etc. otherwise.
            let stream = match field_int(vm, recv, "rd_usage") {
                4 => 4,
                5..=10 => 5,
                2 | 3 => 0,
                13 => 5,
                _ => 3,
            };
            Value::Int(stream)
        }
        _ => return Ok(None),
    };
    Ok(Some(v))
}

fn audio_attributes_builder(
    vm: &mut Engine,
    name: &str,
    sig: &str,
    recv: ObjRef,
    args: &[Value],
) -> Result<Option<Value>, VmExit> {
    let v = match (name, sig) {
        ("<init>", "()V") => {
            set_int(vm, recv, "rd_usage", 0)?;
            set_int(vm, recv, "rd_content_type", 0)?;
            set_int(vm, recv, "rd_flags", 0)?;
            Value::Null
        }
        ("setUsage", "(I)Landroid/media/AudioAttributes$Builder;") => {
            set_int(vm, recv, "rd_usage", arg_int(args, 0))?;
            Value::Obj(recv)
        }
        ("setContentType", "(I)Landroid/media/AudioAttributes$Builder;") => {
            set_int(vm, recv, "rd_content_type", arg_int(args, 0))?;
            Value::Obj(recv)
        }
        ("setFlags", "(I)Landroid/media/AudioAttributes$Builder;") => {
            set_int(vm, recv, "rd_flags", arg_int(args, 0))?;
            Value::Obj(recv)
        }
        ("setLegacyStreamType", "(I)Landroid/media/AudioAttributes$Builder;")
        | ("setAllowedCapturePolicy", "(I)Landroid/media/AudioAttributes$Builder;") => {
            Value::Obj(recv)
        }
        ("build", "()Landroid/media/AudioAttributes;") => {
            let attrs = vm.new_object(AUDIO_ATTRIBUTES)?;
            let usage = field_int(vm, recv, "rd_usage");
            let content = field_int(vm, recv, "rd_content_type");
            let flags = field_int(vm, recv, "rd_flags");
            set_int(vm, attrs, "rd_usage", usage)?;
            set_int(vm, attrs, "rd_content_type", content)?;
            set_int(vm, attrs, "rd_flags", flags)?;
            Value::Obj(attrs)
        }
        _ => return Ok(None),
    };
    Ok(Some(v))
}
