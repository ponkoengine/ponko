//! Decoding a sound a few packets at a time.

use std::io::Cursor;

/// How much of a sound one step decodes, in bytes.
const PART_BYTES: usize = 64 * 1024;

/// A sound decoded a few packets at a time, into what `decode_sound` makes.
pub struct SoundSlices {
    reader: Box<dyn symphonia::core::formats::FormatReader>,
    decoder: Box<dyn symphonia::core::codecs::audio::AudioDecoder>,
    track: u32,
    sample_rate: u32,
    frames: Vec<kira::Frame>,
    /// One packet's samples, interleaved (reused).
    samples: Vec<f32>,
    loop_points: Option<crate::loop_points::LoopPoints>,
}

impl SoundSlices {
    /// Opens `bytes` as Kira's loader does (the same probe and codecs),
    /// decoding no samples yet.
    pub fn new(bytes: Vec<u8>) -> Result<Self, String> {
        crate::sound_file::guarded(|| Self::open(bytes))
    }

    fn open(bytes: Vec<u8>) -> Result<Self, String> {
        use symphonia::core::codecs::CodecParameters;
        use symphonia::core::formats::TrackType;
        use symphonia::core::io::MediaSourceStream;
        let fail = |e: &dyn std::fmt::Display| format!("could not decode the sound: {e}");
        let loop_points = crate::loop_points::LoopPoints::of(&bytes);
        let stream = MediaSourceStream::new(Box::new(Cursor::new(bytes)), Default::default());
        let reader = symphonia::default::get_probe()
            .probe(&Default::default(), stream, Default::default(), Default::default())
            .map_err(|e| fail(&e))?;
        let no_track = || fail(&"the file has no default audio track");
        let track = reader.default_track(TrackType::Audio).ok_or_else(no_track)?;
        let Some(CodecParameters::Audio(params)) = track.codec_params.as_ref() else {
            return Err(no_track());
        };
        let sample_rate = params.sample_rate.ok_or_else(|| fail(&"the sample rate is unknown"))?;
        crate::sound_file::check_params(params).map_err(|e| fail(&e))?;
        crate::sound_file::check_length(track.num_frames).map_err(|e| fail(&e))?;
        let decoder = symphonia::default::get_codecs()
            .make_audio_decoder(params, &Default::default())
            .map_err(|e| fail(&e))?;
        let track = track.id;
        Ok(Self {
            reader,
            decoder,
            track,
            sample_rate,
            frames: Vec::new(),
            samples: Vec::new(),
            loop_points,
        })
    }

    /// Decodes the next few packets; `Ok(true)` at the end of the sound.
    pub fn step(&mut self) -> Result<bool, String> {
        crate::sound_file::guarded(|| self.decode_packets())
    }

    fn decode_packets(&mut self) -> Result<bool, String> {
        let fail = |e: &dyn std::fmt::Display| format!("could not decode the sound: {e}");
        let goal = self.frames.len() + PART_BYTES / std::mem::size_of::<kira::Frame>();
        while self.frames.len() < goal {
            let packet = match self.reader.next_packet() {
                Ok(Some(packet)) => packet,
                Ok(None) => return Ok(true),
                Err(e) => return Err(fail(&e)),
            };
            if packet.track_id != self.track {
                continue;
            }
            let buffer = self.decoder.decode(&packet).map_err(|e| fail(&e))?;
            let channels = buffer.num_planes();
            buffer.copy_to_vec_interleaved(&mut self.samples);
            // The header may have said nothing, or lied: stop at the limit.
            let frames = (self.frames.len() + self.samples.len() / channels.max(1)) as u64;
            crate::sound_file::check_length(Some(frames)).map_err(|e| fail(&e))?;
            match channels {
                1 => self
                    .frames
                    .extend(self.samples.iter().map(|&s| kira::Frame::from_mono(s))),
                2 => self.frames.extend(
                    self.samples
                        .as_chunks::<2>()
                        .0
                        .iter()
                        .map(|[l, r]| kira::Frame::new(*l, *r)),
                ),
                _ => return Err(fail(&"unsupported channel configuration")),
            }
        }
        Ok(false)
    }

    /// The decoded sound, once [`step`](Self::step) said it is done.
    pub fn finish(self) -> crate::backend::Decoded {
        crate::backend::Decoded {
            sample_rate: self.sample_rate,
            frames: self.frames.into(),
            loop_points: self.loop_points,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 16-bit WAV of `frames` frames at 44.1 kHz, `channels` 1 or 2.
    fn wav(frames: u32, channels: u16) -> Vec<u8> {
        let data = frames * 2 * u32::from(channels);
        let mut out = Vec::new();
        out.extend_from_slice(b"RIFF");
        out.extend_from_slice(&(36 + data).to_le_bytes());
        out.extend_from_slice(b"WAVEfmt ");
        out.extend_from_slice(&16u32.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&channels.to_le_bytes());
        out.extend_from_slice(&44_100u32.to_le_bytes());
        out.extend_from_slice(&(44_100 * 2 * u32::from(channels)).to_le_bytes());
        out.extend_from_slice(&(2 * channels).to_le_bytes());
        out.extend_from_slice(&16u16.to_le_bytes());
        out.extend_from_slice(b"data");
        out.extend_from_slice(&data.to_le_bytes());
        for i in 0..frames * u32::from(channels) {
            out.extend_from_slice(&((i.wrapping_mul(2_654_435_761) >> 16) as i16).to_le_bytes());
        }
        out
    }

    #[test]
    fn sliced_sounds_decode_to_exactly_what_the_one_piece_decode_makes() {
        for channels in [1, 2] {
            let bytes = wav(100_000, channels);
            let whole = crate::backend::decode_detached(bytes.clone()).unwrap();
            let mut sound = SoundSlices::new(bytes).unwrap();
            let mut slices = 1;
            while !sound.step().unwrap() {
                slices += 1;
            }
            assert!(slices > 10, "{channels} channels: {slices} slices");
            let parts = sound.finish();
            assert_eq!(parts.sample_rate, whole.sample_rate);
            assert_eq!(parts.frames.len(), whole.frames.len(), "{channels} channels");
            assert!(parts.frames == whole.frames, "{channels} channels: other samples");
        }
    }

    #[test]
    fn a_file_that_is_not_a_sound_fails_when_opened() {
        let error = SoundSlices::new(b"not a sound at all".to_vec()).err().unwrap();
        assert!(error.starts_with("could not decode the sound"), "{error}");
    }
}
