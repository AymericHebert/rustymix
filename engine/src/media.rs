//! Audio formats as the audio engine passes them: `IAudioMediaType` objects around a WAVEFORMATEX. We read the ones we are
//! given, and make our own for the format we suggest when we are asked about one we cannot take. From rustyeq, see `lib.rs`.

use std::mem::size_of;

use windows::Win32::Media::Audio::Apo::{IAudioMediaType, IAudioMediaType_Impl, UNCOMPRESSEDAUDIOFORMAT};
use windows::Win32::Media::Audio::{WAVEFORMATEX, WAVEFORMATEXTENSIBLE, WAVEFORMATEXTENSIBLE_0};
use windows::Win32::Media::Multimedia::KSDATAFORMAT_SUBTYPE_IEEE_FLOAT;
use windows::core::{BOOL, GUID, Ref, Result, implement};

const WAVE_FORMAT_IEEE_FLOAT: u16 = 3;
const WAVE_FORMAT_EXTENSIBLE: u16 = 0xFFFE;
const KSDATAFORMAT_SUBTYPE_PCM: GUID = GUID::from_u128(0x00000001_0000_0010_8000_00aa00389b71);

/// What the engine needs to know about a format.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fmt {
    pub rate: u32,
    pub channels: u16,
    pub bits: u16,
    pub float: bool,
    /// 0 when the format has none (a plain WAVEFORMATEX).
    pub mask: u32,
}

impl Fmt {
    /// The one kind of sample the engine takes. (With more channels than it can process it still lets the sound through.)
    pub fn is_supported(&self) -> bool {
        self.float && self.bits == 32 && self.channels > 0 && self.rate > 0
    }

    /// Whether sound can go from one to the other as it is. The speaker layout does not matter: a program that describes its
    /// stream the short way gives none, while the device's end has one.
    pub fn same_sound(&self, other: &Fmt) -> bool {
        Fmt { mask: 0, ..*self } == Fmt { mask: 0, ..*other }
    }

    /// The same rate, channels and mask as float32: what we suggest in place of a format we cannot take.
    pub fn as_float32(&self) -> Fmt {
        Fmt { bits: 32, float: true, ..*self }
    }
}

/// Reads the format of `t`. None when it is not a plain PCM or float format we can describe.
pub fn read(t: &IAudioMediaType) -> Option<Fmt> {
    // SAFETY: GetAudioFormat returns a pointer into the media type, which `t` keeps alive; it may not be aligned.
    unsafe {
        let p = t.GetAudioFormat();
        if p.is_null() {
            return None;
        }
        let f = p.read_unaligned();
        let (tag, bits, channels, rate) = (f.wFormatTag, f.wBitsPerSample, f.nChannels, f.nSamplesPerSec);
        let (float, mask) = if tag == WAVE_FORMAT_IEEE_FLOAT {
            (true, 0)
        } else if tag == WAVE_FORMAT_EXTENSIBLE && f.cbSize >= 22 {
            let x = (p as *const WAVEFORMATEXTENSIBLE).read_unaligned();
            ({ x.SubFormat } == KSDATAFORMAT_SUBTYPE_IEEE_FLOAT, { x.dwChannelMask })
        } else {
            (false, 0)
        };
        Some(Fmt { rate, channels, bits, float, mask })
    }
}

/// An `IAudioMediaType` of our own, always in the WAVEFORMATEXTENSIBLE form.
#[implement(IAudioMediaType)]
struct MediaType {
    fmt: WAVEFORMATEXTENSIBLE,
}

/// Makes a media type for `f`.
pub fn media_type(f: Fmt) -> IAudioMediaType {
    let block = f.channels * (f.bits / 8);
    let fmt = WAVEFORMATEXTENSIBLE {
        Format: WAVEFORMATEX {
            wFormatTag: WAVE_FORMAT_EXTENSIBLE,
            nChannels: f.channels,
            nSamplesPerSec: f.rate,
            nAvgBytesPerSec: f.rate * block as u32,
            nBlockAlign: block,
            wBitsPerSample: f.bits,
            cbSize: (size_of::<WAVEFORMATEXTENSIBLE>() - size_of::<WAVEFORMATEX>()) as u16,
        },
        Samples: WAVEFORMATEXTENSIBLE_0 { wValidBitsPerSample: f.bits },
        dwChannelMask: f.mask,
        SubFormat: if f.float { KSDATAFORMAT_SUBTYPE_IEEE_FLOAT } else { KSDATAFORMAT_SUBTYPE_PCM },
    };
    MediaType { fmt }.into()
}

impl IAudioMediaType_Impl for MediaType_Impl {
    fn IsCompressedFormat(&self) -> Result<BOOL> {
        Ok(BOOL(0))
    }

    fn IsEqual(&self, other: Ref<IAudioMediaType>) -> Result<u32> {
        // the flags are AUDIOMEDIATYPE_EQ_FORMAT_TYPES (1), _DATA (2) and _USER_DATA (4): set for what is equal
        let Some(other) = other.as_ref() else { return Err(windows::Win32::Foundation::E_POINTER.into()) };
        let same = read(other) == Some(fmt_of(&self.fmt));
        Ok(if same { 7 } else { 0 })
    }

    fn GetAudioFormat(&self) -> *mut WAVEFORMATEX {
        &self.fmt as *const WAVEFORMATEXTENSIBLE as *mut WAVEFORMATEX
    }

    fn GetUncompressedAudioFormat(&self, out: *mut UNCOMPRESSEDAUDIOFORMAT) -> Result<()> {
        if out.is_null() {
            return Err(windows::Win32::Foundation::E_POINTER.into());
        }
        let f = self.fmt;
        let (bits, channels, rate) = (f.Format.wBitsPerSample, f.Format.nChannels, f.Format.nSamplesPerSec);
        let sub = f.SubFormat;
        let mask = f.dwChannelMask;
        // SAFETY: `out` is the caller's, checked for null.
        unsafe {
            out.write(UNCOMPRESSEDAUDIOFORMAT {
                guidFormatType: sub,
                dwSamplesPerFrame: channels as u32,
                dwBytesPerSampleContainer: (bits / 8) as u32,
                dwValidBitsPerSample: bits as u32,
                fFramesPerSecond: rate as f32,
                dwChannelMask: mask,
            });
        }
        Ok(())
    }
}

fn fmt_of(x: &WAVEFORMATEXTENSIBLE) -> Fmt {
    Fmt {
        rate: x.Format.nSamplesPerSec,
        channels: x.Format.nChannels,
        bits: x.Format.wBitsPerSample,
        float: { x.SubFormat } == KSDATAFORMAT_SUBTYPE_IEEE_FLOAT,
        mask: x.dwChannelMask,
    }
}
