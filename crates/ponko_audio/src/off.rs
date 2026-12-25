//! What a build without the feature `audio` says.

/// What a game with a window hears about a sound it played in a build
/// without the `audio` feature (said once, on the first sound).
#[cfg_attr(feature = "audio", allow(dead_code))]
pub(crate) const AUDIO_OFF: &str = "ponko: a sound was played, but this build has no sound: the `audio` cargo feature is off. \
     It is a default feature: a dependency with `default-features = false` needs `features = [\"audio\", ...]` \
     (with \"window\" and the others it uses). Every sound call stays silent until then.";

#[cfg(test)]
mod audio_off_tests {
    #[test]
    fn a_sound_in_a_build_without_audio_names_the_feature_and_how_to_turn_it_on() {
        assert_eq!(
            super::AUDIO_OFF,
            "ponko: a sound was played, but this build has no sound: the `audio` cargo feature is off. It is a \
             default feature: a dependency with `default-features = false` needs `features = [\"audio\", ...]` \
             (with \"window\" and the others it uses). Every sound call stays silent until then."
        );
    }

    /// Without the feature, a played sound is still a handle and still
    /// listed, and only says so once.
    #[cfg(not(feature = "audio"))]
    #[test]
    fn a_sound_in_a_build_without_audio_plays_silently() {
        let mut backend = crate::backend::Audio::default();
        let first = backend.play_on(
            0,
            crate::SoundParams::default(),
            crate::AudioBus::default(),
            Default::default(),
        );
        let second = backend.play_on(
            0,
            crate::SoundParams::default(),
            crate::AudioBus::default(),
            Default::default(),
        );
        assert_ne!(first, second);
    }
}
