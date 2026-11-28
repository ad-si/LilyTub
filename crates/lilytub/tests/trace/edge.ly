\version "2.26.0"
\include "trace.ily"

%% Context searches limited to one direction.
\trace \layout { } \new Staff = "s" { c'4 #(ascend-to-context #{ d'4 #} 'Staff "s") #(ascend-to-context #{ e'4 #} 'Staff "nope") #(ascend-to-context #{ f'4 #} 'Voice) }
\trace \layout { } \new Staff = "s" { #(descend-to-context #{ d'4 #} 'Voice "v") #(descend-to-context #{ e'4 #} 'Staff "t") #(descend-to-context #{ f'4 #} 'Voice "v") #(descend-to-context #{ g'4 #} 'NoSuchContext) }
\trace \layout { } << \new Staff = "a" { c'1 } \new Staff = "b" { #(ascend-to-context #{ d'4 #} 'Staff "a") #(descend-to-context #{ e'4 #} 'Staff "a") \context Staff = "a" { f'4 } } >>

%% \initialContextFrom.
\trace \layout { } { \initialContextFrom \new Staff = "x" { c'4 } d'4 \context Staff = "x" e'4 }
\trace \layout { } { \initialContextFrom { } d'4 \initialContextFrom \context Voice = "v" { c'4 } \override NoteHead.color = #red e'4 }

%% Music whose length is not what its elements say.
\trace \layout { } { #(make-music 'SequentialMusic 'elements (list #{ c'2 #}) 'elements-callback (lambda (m) (list #{ e'4 #}))) d'4 }
\trace \layout { } { #(make-music 'SequentialMusic 'elements (list #{ c'4 #}) 'elements-callback (lambda (m) (list #{ e'4 #} #{ f'4 #} #{ g'4 #}))) d'4 }
\trace \layout { } { #(make-music 'SequentialMusic 'elements (list #{ c'4 #}) 'elements-callback (lambda (m) '())) d'4 }
\trace \layout { } #(make-music 'SequentialMusic 'elements (list #{ c'4 #}) 'elements-callback (lambda (m) (list #{ e'2 #})))
\trace \layout { } << #(make-music 'SequentialMusic 'elements (list #{ c'2 #}) 'elements-callback (lambda (m) (list #{ e'4 #}))) { d'4 d'4 d'4 } >>
\trace \layout { } { #(make-music 'SequentialMusic 'elements (list #{ c'2 #}) 'elements-callback (lambda (m) (list 'junk #{ e'4 #} 5))) d'4 }

%% Music types that use the plain iterators.
\trace \layout { } { #(make-music 'Music) c'4 #(make-music 'Music 'length (ly:make-moment 1/4)) d'4 #(make-music 'UnfoldedSpeccedMusic 'element #{ e'4 #}) f'4 }
\trace \layout { } { #(make-music 'ApplyContext 'procedure 3) c'4 #(make-music 'EventChord) #(make-music 'EventChord 'duration (ly:make-duration 2)) d'4 }
\trace \layout { } { #(make-music 'ContextSpeccedMusic 'context-type 'Staff) #(make-music 'ContextSpeccedMusic 'context-type 'Voice 'create-new #t) c'4 #(make-music 'GraceMusic) d'4 #(make-music 'TimeScaledMusic 'numerator 2 'denominator 3) e'4 }
\trace \layout { } { c'4 #(make-music 'VoltaRepeatedMusic 'types '(folded-repeated-music) 'repeat-count 2 'element #{ { d'4 \alternative { \volta 1 { e'4 } \volta 2 { f'4 } } } #}) #(make-music 'ContextChange 'change-to-type 'Staff 'change-to-id "x" 'change-tag 'none) e'4 }

%% \change while other iterators sit in the context that is left.
\trace \layout { } \new PianoStaff << \new Staff = "up" << { c'4 \change Staff = "down" d'4 e'4 } { e'2 \new Voice { g'4 } } >> \new Staff = "down" { s2. } >>
\trace \layout { } \new PianoStaff << \new Staff = "up" { \context Staff \applyContext #(lambda (c) (format #t "in ~a\n" (trace-value c))) \change Staff = "down" \context Staff \applyContext #(lambda (c) (format #t "in ~a\n" (trace-value c))) c'4 \context Staff \applyContext #(lambda (c) (format #t "in ~a\n" (trace-value c))) d'4 } \new Staff = "down" { s2 } >>
\trace \layout { } \new PianoStaff << \new Staff = "up" { c'4 \change Staff = "down" d'4 \new Voice { e'4 } f'4 } \new Staff = "down" { s1 } >>
\trace \layout { } \new PianoStaff << \new Staff = "up" { \tuplet 3/2 { c'8 \change Staff = "down" d'8 e'8 } \repeat volta 2 { f'4 \change Staff = "up" g'4 } \grace { \change Staff = "down" a'8 } b'4 } \new Staff = "down" { s1 } >>
\trace \layout { } \new PianoStaff << \new Staff = "up" { s1 } \new Staff = "down" { s1 } \new Voice \autoChange { c'4 \tag #'x { c4 \change Staff = "up" d4 } e4 } >>

%% Context properties after each step.
#(set! trace-properties '(instrumentName fontSize associatedVoiceContext measurePosition))
\trace \layout { } { \set Staff.instrumentName = "a" c'4 \once \set fontSize = 3 d'4 \unset Staff.instrumentName \set Score.fontSize = -1 e'4 }
\trace \layout { } << \new Voice = "one" { c'4 d'2 e'4 } \new Voice = "two" { g4 a b c' } \new Lyrics \lyricsto "one" { a \set associatedVoice = "two" b c \set associatedVoice = "one" d } >>
\trace \layout { } { \set Timing.timing = ##t \set Score.alternativeRestores = #'(measurePosition fontSize) \set Timing.measurePosition = #(ly:make-moment 1/4) \set Staff.fontSize = 2 \repeat volta 3 { c'4 \alternative { \volta 1 { \set Timing.measurePosition = #(ly:make-moment 3/4) \set Staff.fontSize = 5 d'4 } \volta 2 { \set Staff.fontSize = 6 e'4 } \volta 3 { \grace f'8 g'4 } } } }
#(set! trace-properties '())

%% Articulations nobody listens to stay in their note; those somebody
%% listens to are broadcast after it.
#(set! trace-event-classes '(note-event Prepare CreateContext))
\trace \layout { } { c'4-.->\f( d'4)\harmonic <e' g'>4-. }
#(set! trace-event-classes '(rhythmic-event script-event span-event Prepare))
\trace \layout { } { c'4-.->\f( d'4)\harmonic-1 <e' g'-2>4-. r4-\fermata R1-\fermata \grace f'8-> g'4 }
#(set! trace-event-classes '(StreamEvent))
