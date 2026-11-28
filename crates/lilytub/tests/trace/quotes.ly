\version "2.26.0"
\include "trace.ily"

flute = \relative { c''4 d8 e f4-. g( | a2) b4 r | \tuplet 3/2 { c8 b a } g2. }
clarinet = { \transposition bes c'4 d' e' f' | g'1 }
gracy = { c'4 \grace { d'16 e' } f'4 \acciaccatura g'8 a'2 }
chordy = << { c'4 d' } \\ { e2 } >>

\addQuote "flute" \flute
\addQuote "clarinet" \clarinet
\addQuote "gracy" \gracy
\addQuote "chordy" \chordy

%% \quoteDuring over all, part, the end of and beyond the quoted music.
\trace \layout { } { \quoteDuring "flute" { s1 } c'1 }
\trace \midi { } { \quoteDuring "flute" { s1 } c'1 }
\trace \layout { } { c'2 \quoteDuring "flute" { s2 s4 } d'4 }
\trace \layout { } { R1*2 \quoteDuring "flute" { s1*3 } }
\trace \layout { } { \quoteDuring "flute" { c'4 d' } }
\trace \layout { } \new Staff << \new Voice { \quoteDuring "flute" { s1*2 } } \new Voice { c'1 d'1 } >>

%% Event types.
\trace \layout { } { \set Score.quotedEventTypes = #'(note-event articulation-event slur-event) \quoteDuring "flute" { s1*2 } }
\trace \layout { } { \set Staff.quotedEventTypes = #'() \quoteDuring "flute" { s1 } }
\trace \layout { } { \set Score.quotedCueEventTypes = #'(rest-event) \quoteDuring "flute" { s1*2 } \cueDuring "flute" #UP { s1 } }
\trace \layout { } { \set Score.quotedEventTypes = #'(StreamEvent) \quoteDuring "clarinet" { s1 } }

%% Transposition.
\trace \layout { } { \quoteDuring "clarinet" { s1 } }
\trace \layout { } { \transposition f \quoteDuring "clarinet" { s1 } \quoteDuring "flute" { s1 } }
\trace \layout { } { \set Staff.instrumentTransposition = #(ly:make-pitch -1 6 FLAT) \quoteDuring "clarinet" { s1 } }
\trace \layout { } { \transposedCueDuring "clarinet" #UP c'' { s1 } \transposedCueDuring "flute" #DOWN bes { s2 } }

%% Cues.
\trace \layout { } { \cueDuring "flute" #UP { R1 } c'1 }
\trace \layout { } \new Staff \new Voice = "main" { \cueDuring "flute" #DOWN { c'2 d'2 } e'1 }
\trace \layout { } { \cueDuringWithClef "flute" #UP "bass" { R1 } c'1 }
\trace \midi { } { \cueDuring "flute" #UP { R1 } c'1 }
\trace \layout { } << \new Staff { \cueDuring "flute" #UP { R1 } } \new Staff { \cueDuring "clarinet" #DOWN { s1 } } >>
\trace \layout { } \new Staff << \context Voice = "cue" { s2 } { \cueDuring "flute" #UP { R1 } } >>

%% Grace notes and polyphony in the quoted music.
\trace \layout { } { \quoteDuring "gracy" { s1 } }
\trace \layout { } { c'4 \quoteDuring "gracy" { \grace s8 s4 } r2 }
\trace \layout { } { c'4 \quoteDuring "gracy" { s4 \grace s8 s4 } r4 }
\trace \layout { } { \quoteDuring "chordy" { s2 } }

%% Unknown quotes, quotes without music, quotes starting late and in parallel.
\trace \layout { } { \quoteDuring "nobody" { c'4 } d'4 }
\trace \layout { } { \quoteDuring "flute" { } c'4 }
\trace \layout { } << { s2 \quoteDuring "flute" { s2 } } \new Staff { c'1 } >>
\trace \layout { } { \repeat unfold 2 { \quoteDuring "flute" { s2 } } }
\trace \layout { } { \partial 4 \quoteDuring "flute" { s4 s1 } }
\trace \layout { } \new Staff { \quoteDuring "flute" { s4 \new Voice { s4 } s2 } }
\trace \layout { } { \quoteDuring "flute" << { s1 } \new Voice { g1 } >> }

%% The quote iterator fed directly with event vectors.
\trace \layout { } { #(make-music 'QuoteMusic 'iterator-ctor ly:quote-iterator::constructor 'element #{ s2 #} 'quoted-events (vector (list (cons (ly:make-moment 0) #f) (list (ly:make-stream-event (ly:make-event-class 'note-event) (list (cons 'pitch (ly:make-pitch 0 0)) (cons 'duration (ly:make-duration 2)))) #t)) (list (cons (ly:make-moment 1/4) (ly:make-pitch 0 1)) (list 'not-an-event #t) (list (ly:make-stream-event (ly:make-event-class 'note-event) (list (cons 'pitch (ly:make-pitch 0 2)) (cons 'duration (ly:make-duration 2)))) #t)))) }
\trace \layout { } { #(make-music 'QuoteMusic 'iterator-ctor ly:quote-iterator::constructor 'element #{ s2 #} 'quoted-events 'not-a-vector 'quoted-context-type 'Voice 'quoted-context-id "side") c'4 }
\trace \layout { } { #(make-music 'QuoteMusic 'iterator-ctor ly:quote-iterator::constructor 'element #{ s2 #} 'quoted-events (vector) 'quoted-context-type 'NoSuchContext 'quoted-context-id "side") c'4 }
\trace \layout { } { \set Score.quotedCueEventTypes = #'(StreamEvent) #(make-music 'QuoteMusic 'iterator-ctor ly:quote-iterator::constructor 'element #{ s2 #} 'quoted-transposition (ly:make-pitch 0 2) 'quoted-context-type 'Voice 'quoted-context-id "cue" 'quoted-events (vector (list (cons (ly:make-moment 0) (ly:make-pitch -1 6 FLAT)) (list (ly:make-stream-event (ly:make-event-class 'note-event) (list (cons 'pitch (ly:make-pitch 0 0)) (cons 'duration (ly:make-duration 2)))) #t) (list (ly:make-stream-event (ly:make-event-class 'key-change-event) (list (cons 'tonic (ly:make-pitch 0 0)) (cons 'pitch-alist '((0 . 0) (1 . 0) (6 . -1/2))))) #t)))) }
