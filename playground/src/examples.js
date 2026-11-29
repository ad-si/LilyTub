// The playground's example scores.  smoke-test.mjs typesets each one.

export const examples = [
  {
    name: "Melody",
    source: String.raw`\version "2.26.0"

\header {
  title = "A Little Melody"
  composer = "LilyTub Playground"
}

\score {
  \relative c'' {
    \key g \major
    \time 3/4
    \tempo "Andante" 4 = 88

    d4\mp( b g) | a( b c) | d2 e8( d) | b2. |
    c4( e c) | b( d b) | a( g fis) | g2.\fermata \bar "|."
  }
  \layout { }
  \midi { }
}
`,
  },
  {
    name: "Piano",
    source: String.raw`\version "2.26.0"

\header { title = \markup \column { "Piano Sketch" \vspace #0.5 } }

upper = \relative c'' {
  \clef treble \key f \major \time 4/4
  a8( c f c a c f c) | bes( d f d bes d f d) |
  << { c2 a } \\ { f4 e f2 } >> | <f a c f>1\arpeggio \bar "|."
}

lower = \relative c {
  \clef bass \key f \major \time 4/4
  f,4\p a c a | bes d f d | c1 | <f, c' f>1\arpeggio
}

\score {
  \new PianoStaff \with { instrumentName = "Piano" } <<
    \new Staff = "upper" \upper
    \new Staff = "lower" \lower
  >>
  \layout { }
  \midi { \tempo 4 = 72 }
}
`,
  },
  {
    name: "Lead sheet",
    source: String.raw`\version "2.26.0"

\header { title = \markup \column { "Lead Sheet" \vspace #0.5 } }

harmonies = \chordmode {
  c2 a:m | f g:7 | c1 |
}

melody = \relative c'' {
  \key c \major
  g4 e8 e a4 a8 g | f4 a g2 | e1 \bar "|."
}

words = \lyricmode {
  Here we sing a lit -- tle song, all a -- long.
}

\score {
  <<
    \new ChordNames \harmonies
    \new Staff \new Voice = "tune" \melody
    \new Lyrics \lyricsto "tune" \words
  >>
  \layout { }
  \midi { \tempo 4 = 100 }
}
`,
  },
  {
    name: "Guitar tablature",
    source: String.raw`\version "2.26.0"

music = \relative c {
  \time 4/4
  e8 b' e g b4 g | <a, e' a cis>2 <d a' d fis> |
  e,16 b' e g b e b g e b e, b' e1\fermata
}

\score {
  <<
    \new Staff { \clef "treble_8" \music }
    \new TabStaff { \music }
  >>
  \layout { }
  \midi { \tempo 4 = 80 }
}
`,
  },
  {
    name: "Drums",
    source: String.raw`\version "2.26.0"

up = \drummode { hh8 hh hh hh hh hh hh hh | hh hh hh hh cymc2 }
down = \drummode { bd4 sn8 bd bd4 sn | bd4 sn8 bd bd2 }

\score {
  \new DrumStaff <<
    \new DrumVoice { \voiceOne \up }
    \new DrumVoice { \voiceTwo \down }
  >>
  \layout { }
  \midi { \tempo 4 = 110 }
}
`,
  },
  {
    name: "Scheme",
    source: String.raw`\version "2.26.0"

% Music functions and markup commands are written in Scheme,
% which LilyTub interprets just as LilyPond does.

#(define-markup-command (boxed-title layout props text) (markup?)
   (interpret-markup layout props
     #{ \markup \rounded-box \pad-markup #1 \fontsize #3 #text #}))

transposeUp =
#(define-music-function (steps music) (integer? ly:music?)
   (transpose (ly:make-pitch 0 0) (ly:make-pitch 0 steps) music))

theme = \relative { c'8 d e f g4 g | a8 g f e d2 }

\markup \boxed-title "Sequence"

\score {
  {
    \theme
    \transposeUp 1 \theme
    \transposeUp 2 \theme
    #(make-music 'NoteEvent
       'pitch (ly:make-pitch 1 0)
       'duration (ly:make-duration 0))
    \bar "|."
  }
}
`,
  },
]
