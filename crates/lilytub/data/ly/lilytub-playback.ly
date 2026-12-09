%%%% LilyTub's own: what LilyTub adds to the MIDI output of a score
%%%% that is played (`lilytub play', `lilytub audio', LilyTub Studio),
%%%% included before it.  It sets the default \midi block, which those
%%%% of the score start from.
%%%%
%%%% Tempo_word_performer plays tempo words (rit., accel., a tempo, ...)
%%%% as tempo changes, and Arpeggio_performer rolls chords with
%%%% \arpeggio.

\midi {
  \context {
    \Score
    \consists Tempo_word_performer
  }
  \context {
    \Voice
    \consists Arpeggio_performer
  }
}
