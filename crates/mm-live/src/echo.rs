//! Echo and barge-in. Without echo cancellation the mic hears the speakers, and the model would
//! hear itself and stop mid-sentence. While the model is audibly talking, the mic is replaced by
//! silence, unless the person is clearly louder than the echo for a few chunks in a row: that is
//! a barge-in, and playback is cut at once instead of waiting for the service to notice.
//! (Headphones avoid the whole problem.)

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gate {
    /// Send the mic audio as it is.
    Send,
    /// The model is talking and this is probably its echo: send silence.
    Silence,
    /// The person started talking over the model: stop playback, then send audio.
    BargeIn,
}

#[derive(Clone, Debug)]
pub struct EchoGate {
    rms: f32,
    chunks: u32,
    loud: u32,
    barged: bool,
}

impl EchoGate {
    pub fn new(barge_rms: f32, barge_chunks: u32) -> Self {
        EchoGate { rms: barge_rms, chunks: barge_chunks.max(1), loud: 0, barged: false }
    }

    /// One mic chunk: its level and whether the speakers are playing (or just were).
    pub fn process(&mut self, rms: f32, playing: bool) -> Gate {
        if !playing {
            self.loud = 0;
            self.barged = false;
            return Gate::Send;
        }
        if self.barged {
            return Gate::Send;
        }
        if rms >= self.rms {
            self.loud += 1;
            if self.loud >= self.chunks {
                self.barged = true;
                self.loud = 0;
                return Gate::BargeIn;
            }
        } else {
            self.loud = 0;
        }
        Gate::Silence
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_mic_is_open_when_nothing_is_playing() {
        let mut g = EchoGate::new(0.1, 3);
        assert_eq!(g.process(0.0, false), Gate::Send);
        assert_eq!(g.process(0.9, false), Gate::Send);
    }

    #[test]
    fn echo_while_playing_is_silenced() {
        let mut g = EchoGate::new(0.1, 3);
        for _ in 0..50 {
            assert_eq!(g.process(0.04, true), Gate::Silence);
        }
    }

    #[test]
    fn a_short_blip_is_not_a_barge_in_but_sustained_speech_is() {
        let mut g = EchoGate::new(0.1, 3);
        assert_eq!(g.process(0.5, true), Gate::Silence);
        assert_eq!(g.process(0.5, true), Gate::Silence);
        assert_eq!(g.process(0.02, true), Gate::Silence); // streak broken
        assert_eq!(g.process(0.5, true), Gate::Silence);
        assert_eq!(g.process(0.5, true), Gate::Silence);
        assert_eq!(g.process(0.5, true), Gate::BargeIn);
        // After the barge-in the person keeps the floor until playback stops.
        assert_eq!(g.process(0.01, true), Gate::Send);
        assert_eq!(g.process(0.01, false), Gate::Send);
        // A later reply is gated again.
        assert_eq!(g.process(0.01, true), Gate::Silence);
    }
}
