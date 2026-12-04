//! A client for `sirittsd`, the daemon Siri itself uses to speak, via the
//! private SiriTTSService framework.
//!
//! The public AVSpeechSynthesizer API only offers Siri voices to Apple-signed
//! processes, and silently truncates long utterances when writing Siri speech
//! to a buffer. The daemon has neither problem.

use std::ffi::{CStr, c_char, c_int, c_void};
use std::process;
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use block2::{ManualBlockEncoding, RcBlock};
use objc2::encode::{Encode, Encoding};
use objc2::rc::{Allocated, Retained};
use objc2::runtime::{AnyClass, AnyObject, AnyProtocol};
use objc2::{msg_send, sel};
use objc2_foundation::{NSArray, NSData, NSError, NSString};

const CATALOG_FRAMEWORK: &CStr =
    c"/System/Library/PrivateFrameworks/TextToSpeech.framework/TextToSpeech";
const FRAMEWORK: &CStr =
    c"/System/Library/PrivateFrameworks/SiriTTSService.framework/SiriTTSService";
const RTLD_NOW: c_int = 2;

unsafe extern "C" {
    fn dlopen(path: *const c_char, mode: c_int) -> *mut c_void;
    fn signal(signum: c_int, handler: extern "C" fn(c_int)) -> usize;
}

const SIGHUP: c_int = 1;
const SIGINT: c_int = 2;
const SIGTERM: c_int = 15;

/// The signal that interrupted speech, or 0.
static INTERRUPTED: AtomicI32 = AtomicI32::new(0);

extern "C" fn on_signal(signum: c_int) {
    INTERRUPTED.store(signum, Ordering::SeqCst);
}

#[derive(Clone, Debug, PartialEq)]
pub struct Voice {
    pub language: String,
    pub name: String,
}

/// A voice that can be downloaded, with its size in bytes.
#[derive(Clone, Debug, PartialEq)]
pub struct Offered {
    pub voice: Voice,
    pub size: u64,
}

/// Every Siri voice this Mac can download, in any language, from the catalog
/// behind System Settings' Spoken Content voices. sirittsd's own list of
/// "predefined" voices includes some (such as en-US-G) that aren't actually
/// downloadable on a Mac.
pub fn downloadable() -> Result<Vec<Offered>, String> {
    if unsafe { dlopen(CATALOG_FRAMEWORK.as_ptr(), RTLD_NOW) }.is_null() {
        return Err("the TextToSpeech framework isn't available".into());
    }
    unsafe {
        let manager: Option<Retained<AnyObject>> =
            msg_send![class(c"TTSAXResourceManager")?, sharedInstance];
        let manager = manager.ok_or("the voice catalog isn't available")?;
        let all: Option<Retained<NSArray<AnyObject>>> = msg_send![&*manager, allVoices: false];

        let value = |object: &AnyObject, key: &str| -> Option<Retained<AnyObject>> {
            msg_send![object, valueForKey: &*NSString::from_str(key)]
        };
        let string = |object: &AnyObject, key: &str| -> String {
            value(object, key)
                .map(|v| {
                    let d: Retained<NSString> = msg_send![&*v, description];
                    d.to_string()
                })
                .unwrap_or_default()
        };
        let number = |object: &AnyObject, key: &str| -> i64 {
            value(object, key).map_or(0, |v| msg_send![&*v, longLongValue])
        };

        Ok(all
            .map(|list| list.to_vec())
            .unwrap_or_default()
            .iter()
            .filter(|r| {
                string(r, "voiceId").starts_with("com.apple.siri.natural.")
                    && number(r, "canBeDownloaded") != 0
            })
            .map(|r| Offered {
                voice: Voice {
                    language: string(r, "primaryLanguage"),
                    name: string(r, "name"),
                },
                size: number(r, "assetSize").max(0) as u64,
            })
            .collect())
    }
}

/// Audio as delivered by the daemon: linear PCM, or Opus packets when the
/// daemon answers from its cache.
#[derive(Default)]
pub struct Audio {
    pub format: Option<StreamFormat>,
    pub chunks: Vec<Chunk>,
}

pub struct Chunk {
    pub data: Vec<u8>,
    /// Empty for constant-size packets such as PCM.
    pub packets: Vec<PacketDescription>,
}

/// CoreAudio's AudioStreamPacketDescription.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PacketDescription {
    pub start_offset: i64,
    pub variable_frames: u32,
    pub data_byte_size: u32,
}

/// The format sirittsd synthesizes: 16-bit signed integer, mono, 48kHz.
pub const PCM_16_MONO_48K: StreamFormat = StreamFormat {
    sample_rate: 48000.0,
    format_id: u32::from_be_bytes(*b"lpcm"),
    format_flags: 12,
    bytes_per_packet: 2,
    frames_per_packet: 1,
    bytes_per_frame: 2,
    channels: 1,
    bits_per_channel: 16,
    reserved: 0,
};

/// CoreAudio's AudioStreamBasicDescription.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct StreamFormat {
    pub sample_rate: f64,
    pub format_id: u32,
    pub format_flags: u32,
    pub bytes_per_packet: u32,
    pub frames_per_packet: u32,
    pub bytes_per_frame: u32,
    pub channels: u32,
    pub bits_per_channel: u32,
    pub reserved: u32,
}

unsafe impl Encode for StreamFormat {
    const ENCODING: Encoding = Encoding::Struct(
        "AudioStreamBasicDescription",
        &[
            Encoding::Double,
            Encoding::UInt,
            Encoding::UInt,
            Encoding::UInt,
            Encoding::UInt,
            Encoding::UInt,
            Encoding::UInt,
            Encoding::UInt,
            Encoding::UInt,
        ],
    );
}

pub struct Service {
    session: Retained<AnyObject>,
}

impl Service {
    pub fn connect() -> Result<Self, String> {
        if unsafe { dlopen(FRAMEWORK.as_ptr(), RTLD_NOW) }.is_null() {
            return Err("the SiriTTSService framework isn't available".into());
        }
        let session: Retained<AnyObject> =
            unsafe { msg_send![class(c"SiriTTSDaemonSession")?, new] };
        Ok(Self { session })
    }

    /// The Siri voices installed on this Mac.
    pub fn voices(&self) -> Result<Vec<Voice>, String> {
        let reply = Reply::new();
        let r = reply.clone();
        let block = RcBlock::new(move |voices: *mut NSArray<AnyObject>| {
            r.send(voice_list(voices));
        });
        let all: Option<&AnyObject> = None;
        unsafe {
            let _: () = msg_send![&*self.session, downloadedVoicesMatching: all, reply: &*block];
        }
        reply
            .wait(Some(Duration::from_secs(10)))
            .ok_or_else(|| "timed out listing Siri voices".to_string())
    }

    /// Speaks through the default audio output, returning once it's finished.
    ///
    /// The daemon does the playing, so it would carry on talking if we were
    /// killed. Instead, Ctrl-C and friends cancel the speech and exit.
    pub fn speak(&self, voice: &Voice, text: &str, rate: Option<f32>) -> Result<(), String> {
        let request = request(c"SiriTTSSpeechRequest", voice, text, rate)?;
        for signum in [SIGHUP, SIGINT, SIGTERM] {
            unsafe { signal(signum, on_signal) };
        }

        let done = Reply::new();
        let d = done.clone();
        let block = RcBlock::new(move |error: *mut NSError| d.send(error_message(error)));
        unsafe {
            let _: () =
                msg_send![&*self.session, speakWithSpeechRequest: &*request, didFinish: &*block];
        }

        loop {
            if let Some(error) = done.wait(Some(Duration::from_millis(100))) {
                return error.map_or(Ok(()), Err);
            }
            let signum = INTERRUPTED.load(Ordering::SeqCst);
            if signum != 0 {
                unsafe {
                    let _: () = msg_send![&*self.session, cancelWithRequest: &*request];
                }
                done.wait(Some(Duration::from_secs(1)));
                process::exit(128 + signum);
            }
        }
    }

    /// Renders speech to memory instead of playing it.
    pub fn synthesize(
        &self,
        voice: &Voice,
        text: &str,
        rate: Option<f32>,
    ) -> Result<Audio, String> {
        let request = request(c"SiriTTSSynthesisRequest", voice, text, rate)?;

        let audio = Arc::new(Mutex::new(Audio::default()));
        let a = audio.clone();
        let on_audio = RcBlock::new(move |chunk: *mut AnyObject| {
            let Some(chunk) = (unsafe { chunk.as_ref() }) else {
                return;
            };
            let format: StreamFormat = unsafe { msg_send![chunk, asbd] };
            let data: Option<Retained<NSData>> = unsafe { msg_send![chunk, audioData] };
            let packets: Option<Retained<NSData>> = unsafe { msg_send![chunk, packetDescriptions] };
            let packets = packets
                .map(|p| p.to_vec())
                .unwrap_or_default()
                .as_chunks::<{ size_of::<PacketDescription>() }>()
                .0
                .iter()
                .map(|d| PacketDescription {
                    start_offset: i64::from_ne_bytes(d[0..8].try_into().unwrap()),
                    variable_frames: u32::from_ne_bytes(d[8..12].try_into().unwrap()),
                    data_byte_size: u32::from_ne_bytes(d[12..16].try_into().unwrap()),
                })
                .collect();
            let mut audio = a.lock().unwrap();
            audio.format.get_or_insert(format);
            audio.chunks.push(Chunk {
                data: data.map(|d| d.to_vec()).unwrap_or_default(),
                packets,
            });
        });
        unsafe {
            let _: () = msg_send![&*request, setDidGenerateAudio: &*on_audio];
        }

        let done = Reply::new();
        let d = done.clone();
        let block = RcBlock::new(move |error: *mut NSError| d.send(error_message(error)));
        unsafe {
            let _: () =
                msg_send![&*self.session, synthesizeWithRequest: &*request, didFinish: &*block];
        }
        if let Some(error) = done.wait(None).flatten() {
            return Err(error);
        }

        Ok(std::mem::take(&mut *audio.lock().unwrap()))
    }
}

/// sirittsd's XPC interface, used directly for managing voice downloads:
/// the SiriTTSDaemonSession wrappers don't let us give a client id, and
/// subscriptions are kept per client.
pub struct Downloads {
    connection: Retained<AnyObject>,
}

/// The id better-say's voice subscriptions are stored under, separate from
/// Siri's own.
const CLIENT_ID: &str = "com.dan2552.better-say";
const TIMEOUT: Duration = Duration::from_secs(15);

impl Downloads {
    pub fn connect() -> Result<Self, String> {
        if unsafe { dlopen(FRAMEWORK.as_ptr(), RTLD_NOW) }.is_null() {
            return Err("the SiriTTSService framework isn't available".into());
        }
        let protocol = AnyProtocol::get(c"SiriTTSService.DaemonProtocol")
            .ok_or("sirittsd's XPC protocol isn't available")?;

        unsafe {
            // XPC only decodes classes it's told about.
            let classes: Retained<AnyObject> = msg_send![class(c"NSMutableSet")?, set];
            for name in [
                c"NSArray",
                c"NSString",
                c"NSNumber",
                c"SiriTTSSynthesisVoice",
                c"SiriTTSVoiceSubscription",
            ] {
                let cls: *const AnyObject = (class(name)? as *const AnyClass).cast();
                let _: () = msg_send![&*classes, addObject: cls];
            }
            let interface: Retained<AnyObject> =
                msg_send![class(c"NSXPCInterface")?, interfaceWithProtocol: protocol];
            for (selector, of_reply) in [
                (sel!(subscribeWithVoices:clientId:accessoryId:reply:), false),
                (sel!(subscribedVoicesWithClientId:reply:), true),
            ] {
                let _: () = msg_send![
                    &*interface,
                    setClasses: &*classes,
                    forSelector: selector,
                    argumentIndex: 0usize,
                    ofReply: of_reply
                ];
            }

            let name = NSString::from_str("com.apple.sirittsd");
            let connection: Allocated<AnyObject> = msg_send![class(c"NSXPCConnection")?, alloc];
            let connection: Option<Retained<AnyObject>> =
                msg_send![connection, initWithMachServiceName: &*name, options: 0usize];
            let connection = connection.ok_or("couldn't connect to sirittsd")?;
            let _: () = msg_send![&*connection, setRemoteObjectInterface: &*interface];
            let _: () = msg_send![&*connection, resume];
            Ok(Self { connection })
        }
    }

    /// Calls the daemon through a proxy whose connection errors are sent to
    /// the same reply as the result.
    fn call<T: 'static>(
        &self,
        send: impl FnOnce(&AnyObject, Arc<Reply<Result<T, String>>>),
    ) -> Result<T, String> {
        let reply = Reply::new();
        let r = reply.clone();
        let on_error = RcBlock::new(move |error: *mut NSError| {
            r.send(Err(
                error_message(error).unwrap_or_else(|| "XPC error".into())
            ))
        });
        let proxy: Retained<AnyObject> =
            unsafe { msg_send![&*self.connection, remoteObjectProxyWithErrorHandler: &*on_error] };
        send(&proxy, reply.clone());
        reply
            .wait(Some(TIMEOUT))
            .unwrap_or_else(|| Err("sirittsd didn't reply".into()))
    }

    /// The voices better-say has asked to be downloaded.
    pub fn subscribed(&self) -> Result<Vec<Voice>, String> {
        let client = NSString::from_str(CLIENT_ID);
        self.call(|proxy, reply| {
            let block = RcBlock::with_encoding::<_, _, _, ArrayReply>(
                move |subscriptions: *mut NSArray<AnyObject>| {
                    let voices = unsafe { subscriptions.as_ref() }
                        .map(|list| {
                            list.iter()
                                .filter_map(|s| unsafe {
                                    let v: Option<Retained<AnyObject>> = msg_send![&*s, voice];
                                    v.map(|v| voice_info(&v))
                                })
                                .collect()
                        })
                        .unwrap_or_default();
                    reply.send(Ok(voices));
                },
            );
            unsafe {
                let _: () =
                    msg_send![proxy, subscribedVoicesWithClientId: &*client, reply: &*block];
            }
        })
    }

    /// Replaces better-say's subscriptions with `voices`. sirittsd downloads
    /// newly subscribed voices in the background, and macOS eventually
    /// deletes voices no client subscribes to.
    pub fn subscribe(&self, voices: &[Voice]) -> Result<(), String> {
        let voices = voices
            .iter()
            .map(new_voice)
            .collect::<Result<Vec<_>, _>>()?;
        let voices = NSArray::from_retained_slice(&voices);
        let client = NSString::from_str(CLIENT_ID);
        self.call(|proxy, reply| {
            let block =
                RcBlock::with_encoding::<_, _, _, ErrorReply>(move |error: *mut NSError| {
                    reply.send(error_message(error).map_or(Ok(()), Err))
                });
            let accessory: Option<&NSString> = None;
            unsafe {
                let _: () = msg_send![
                    proxy,
                    subscribeWithVoices: &*voices,
                    clientId: &*client,
                    accessoryId: accessory,
                    reply: &*block
                ];
            }
        })
    }
}

// XPC needs replies to be blocks that carry their type signature.
struct ErrorReply;
unsafe impl ManualBlockEncoding for ErrorReply {
    type Arguments = (*mut NSError,);
    type Return = ();
    const ENCODING_CSTR: &'static CStr = cr#"v16@?0@"NSError"8"#;
}

struct ArrayReply;
unsafe impl ManualBlockEncoding for ArrayReply {
    type Arguments = (*mut NSArray<AnyObject>,);
    type Return = ();
    const ENCODING_CSTR: &'static CStr = cr#"v16@?0@"NSArray"8"#;
}

fn voice_list(voices: *mut NSArray<AnyObject>) -> Vec<Voice> {
    unsafe { voices.as_ref() }
        .map(|list| list.iter().map(|v| voice_info(&v)).collect())
        .unwrap_or_default()
}

fn new_voice(voice: &Voice) -> Result<Retained<AnyObject>, String> {
    let language = NSString::from_str(&voice.language);
    let name = NSString::from_str(&voice.name);
    unsafe {
        let v: Allocated<AnyObject> = msg_send![class(c"SiriTTSSynthesisVoice")?, alloc];
        let v: Option<Retained<AnyObject>> =
            msg_send![v, initWithLanguage: &*language, name: &*name];
        v.ok_or_else(|| "couldn't create the Siri voice".to_string())
    }
}

fn class(name: &CStr) -> Result<&'static AnyClass, String> {
    AnyClass::get(name).ok_or_else(|| format!("{} isn't available", name.to_string_lossy()))
}

fn request(
    kind: &CStr,
    voice: &Voice,
    text: &str,
    rate: Option<f32>,
) -> Result<Retained<AnyObject>, String> {
    let v = new_voice(voice)?;
    let text = NSString::from_str(text);
    unsafe {
        let r: Allocated<AnyObject> = msg_send![class(kind)?, alloc];
        let r: Option<Retained<AnyObject>> = msg_send![r, initWithText: &*text, voice: &*v];
        let r = r.ok_or("couldn't create the speech request")?;
        if let Some(rate) = rate {
            let _: () = msg_send![&*r, setRate: rate];
        }
        Ok(r)
    }
}

fn voice_info(voice: &AnyObject) -> Voice {
    let string = |s: Option<Retained<NSString>>| s.map(|s| s.to_string()).unwrap_or_default();
    unsafe {
        Voice {
            language: string(msg_send![voice, language]),
            name: string(msg_send![voice, name]),
        }
    }
}

fn error_message(error: *mut NSError) -> Option<String> {
    unsafe { error.as_ref() }.map(|e| e.localizedDescription().to_string())
}

/// A one-shot value sent from a daemon callback thread.
struct Reply<T> {
    value: Mutex<Option<T>>,
    ready: Condvar,
}

impl<T> Reply<T> {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            value: Mutex::new(None),
            ready: Condvar::new(),
        })
    }

    fn send(&self, value: T) {
        *self.value.lock().unwrap() = Some(value);
        self.ready.notify_all();
    }

    fn wait(&self, timeout: Option<Duration>) -> Option<T> {
        let guard = self.value.lock().unwrap();
        let mut guard = match timeout {
            Some(t) => {
                self.ready
                    .wait_timeout_while(guard, t, |v| v.is_none())
                    .unwrap()
                    .0
            }
            None => self.ready.wait_while(guard, |v| v.is_none()).unwrap(),
        };
        guard.take()
    }
}
