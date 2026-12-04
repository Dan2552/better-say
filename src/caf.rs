//! Writes daemon audio to a CAF file with AudioToolbox. Freshly synthesized
//! speech arrives as linear PCM, but sirittsd answers repeated requests from
//! its cache as Opus packets, so this keeps whatever format it was given and
//! leaves decoding to afconvert.

use std::ffi::c_void;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use std::ptr;

use crate::siri_service::{Audio, PacketDescription, StreamFormat};

type AudioFileId = *mut c_void;
type CfUrl = *const c_void;

const CAF_FILE_TYPE: u32 = u32::from_be_bytes(*b"caff");
const ERASE_FILE: u32 = 1;

#[link(name = "AudioToolbox", kind = "framework")]
unsafe extern "C" {
    fn AudioFileCreateWithURL(
        url: CfUrl,
        file_type: u32,
        format: *const StreamFormat,
        flags: u32,
        file: *mut AudioFileId,
    ) -> i32;
    fn AudioFileWritePackets(
        file: AudioFileId,
        use_cache: u8,
        num_bytes: u32,
        packet_descriptions: *const PacketDescription,
        starting_packet: i64,
        num_packets: *mut u32,
        buffer: *const c_void,
    ) -> i32;
    fn AudioFileClose(file: AudioFileId) -> i32;
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFURLCreateFromFileSystemRepresentation(
        allocator: *const c_void,
        path: *const u8,
        length: isize,
        is_directory: u8,
    ) -> CfUrl;
    fn CFRelease(cf: *const c_void);
}

pub fn write(path: &Path, audio: &Audio) -> Result<(), String> {
    let format = audio.format.ok_or("no audio was produced")?;
    let fail = |what: &str, status: i32| format!("{}: {what} failed ({status})", path.display());

    let bytes = path.as_os_str().as_bytes();
    let url = unsafe {
        CFURLCreateFromFileSystemRepresentation(
            ptr::null(),
            bytes.as_ptr(),
            bytes.len() as isize,
            0,
        )
    };
    if url.is_null() {
        return Err(format!("{}: invalid path", path.display()));
    }
    let mut file: AudioFileId = ptr::null_mut();
    let status =
        unsafe { AudioFileCreateWithURL(url, CAF_FILE_TYPE, &format, ERASE_FILE, &mut file) };
    unsafe { CFRelease(url) };
    if status != 0 {
        return Err(fail("creating the audio file", status));
    }

    let mut packet = 0i64;
    let mut result = Ok(());
    for chunk in audio.chunks.iter().filter(|c| !c.data.is_empty()) {
        let mut packets = if chunk.packets.is_empty() {
            chunk.data.len() as u32 / format.bytes_per_packet.max(1)
        } else {
            chunk.packets.len() as u32
        };
        let descriptions = if chunk.packets.is_empty() {
            ptr::null()
        } else {
            chunk.packets.as_ptr()
        };
        let status = unsafe {
            AudioFileWritePackets(
                file,
                0,
                chunk.data.len() as u32,
                descriptions,
                packet,
                &mut packets,
                chunk.data.as_ptr().cast(),
            )
        };
        if status != 0 {
            result = Err(fail("writing audio", status));
            break;
        }
        packet += packets as i64;
    }

    let status = unsafe { AudioFileClose(file) };
    result.and(if status == 0 {
        Ok(())
    } else {
        Err(fail("closing the audio file", status))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::siri_service::Chunk;

    #[test]
    fn writes_pcm_to_caf() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.caf");
        let audio = Audio {
            format: Some(crate::siri_service::PCM_16_MONO_48K),
            chunks: vec![
                Chunk {
                    data: vec![0; 960],
                    packets: vec![],
                },
                Chunk {
                    data: vec![1; 960],
                    packets: vec![],
                },
            ],
        };
        write(&path, &audio).unwrap();

        let bytes = std::fs::read(&path).unwrap();
        assert_eq!(&bytes[0..4], b"caff");
        assert!(bytes.len() > 1920);
    }

    #[test]
    fn requires_audio() {
        let dir = tempfile::tempdir().unwrap();
        assert!(write(&dir.path().join("a.caf"), &Audio::default()).is_err());
    }
}
