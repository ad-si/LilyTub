\version "2.26.0"
\include "run-engravers.ily"

%% The engravers of slash-repeat-engraver.cc to volta-engraver.cc, as far
%% as they can run without the layout functions that are not ported yet.

\runEngravers "Slash_repeat_engraver" \layout { }
  #`((Voice . (Slash_repeat_engraver)))
  #'() #'()
  { \repeat percent 3 { c'4 } \repeat percent 2 { c'8 d'8 } \repeat percent 2 { c'8. d'16 } }

%% Without currentCommandColumn, so that Slur::add_extra_encompass is not
%% reached; without note columns, so that Slur::add_column is not either.
#(ly:expect-warning "already have slur")
#(ly:expect-warning "cannot end slur")
#(ly:expect-warning "cannot end slur")
#(ly:expect-warning "cannot end slur")
#(ly:expect-warning "unterminated slur")
#(ly:expect-warning "direction of Stream_event invalid: 0")
\runEngravers "Slur_engraver" \layout { }
  #`((Score . (,(columns 'musical)))
     (Voice . (Slur_engraver ,(tracer 'slurMelismaBusy))))
  #'(spanner-id direction) #'()
  {
    c'4( d'4) e'4\=1( f'4\=2^( g'4\=1) a'4\=2)
    % a second slur while one is running, and a stop without a slur
    c'4( d'4( e'4) f'4)
    % simultaneous starts with and without directions
    c'4_(^( d'4) c'4(_( d'4) c'4^(^( d'4)
    % slurs inside a chord
    <c'\=3( e'\=4_(>4 <d'\=3) f'\=4)>4
    \set doubleSlurs = ##t
    <c' e'>4( <d' f'>4)
    \unset doubleSlurs
    % an event without a span direction
    c'4 #(make-music 'SlurEvent)
    % redundant stops, and an unterminated slur
    c'4( d'4)\=1)\=1) e'4(
  }

\runEngravers "Spacing_engraver" \layout { }
  #`((Score . (,(columns 'command 'musical) Spacing_engraver))
     (Staff . (,(once-maker 'StaffSpacing)))
     (Voice . (Note_heads_engraver ,(event-maker 'note-event 'NoteSpacing))))
  #'(shortest-playing-duration shortest-starter-duration used) #'(spacing wishes)
  <<
    \new Staff { c'2 d'4 e'8 f'8 \grace g'8 a'1 \newSpacingSection b'4 c''4 }
    \new Staff { g'4 a'2 b'4 <c' e'>2. r4 \set Score.proportionalNotationDuration = #1/8 d'4 e'4 }
  >>

%% The maker stands in for Arpeggio_engraver.
\runEngravers "Span_arpeggio_engraver" \layout { \context { \Score connectArpeggios = ##t } }
  #`((Score . (Span_arpeggio_engraver))
     (Voice . (,(event-maker 'arpeggio-event 'Arpeggio))))
  #'(transparent) #'(vertically-spanning-surrogate stems side-support-elements)
  <<
    \new Staff { c'4\arpeggio d'4 e'4\arpeggio f'4\arpeggio }
    \new Staff { c'4\arpeggio d'4\arpeggio e'4 f'4\arpeggio }
    \new Staff { c'4\arpeggio d'4 e'4 \set Score.connectArpeggios = ##f f'4\arpeggio }
  >>

%% The makers stand in for Bar_engraver and for the stubs of
%% Span_bar_stub_engraver.
\runEngravers "Span_bar_engraver" \layout { }
  #`((Score . (Span_bar_engraver))
     (Staff . (,(event-maker 'bar-event 'BarLine)))
     (Dynamics . (,(event-maker 'bar-event 'SpanBarStub))))
  #'(allow-span-bar allow-span-bar-above) #'(has-span-bar elements)
  <<
    \new Staff { c'1 \bar "|" c'1 \bar "|" c'1 \bar "|" c'1 }
    \new Dynamics { s1 \bar "|" s1 \bar "|" \override Dynamics.SpanBarStub.allow-span-bar = ##f s1 \bar "|" s1 }
    \new Staff { c'1 \bar "|" \override Staff.BarLine.allow-span-bar = ##f c'1 \bar "|" c'1 \bar "|" c'1 }
    \new Staff { c'1 \bar "|" c'1 \bar "|" c'1 c'1 }
  >>

#(ly:expect-warning "At least one vertical axis group needs to be created in the first time step.")
#(ly:expect-warning "At least one vertical axis group needs to be created in the first time step.")
\runEngravers "Span_bar_stub_engraver without axis groups" \layout { }
  #`((Score . (Span_bar_engraver Span_bar_stub_engraver))
     (Staff . (,(event-maker 'bar-event 'BarLine))))
  #'() #'(elements)
  <<
    \new Staff { c'1 \bar "|" c'1 }
    \new Staff { c'1 \bar "|" c'1 }
  >>

%% Axis groups that are in no alignment: no stubs.
\runEngravers "Span_bar_stub_engraver without alignment" \layout { }
  #`((Score . (Span_bar_engraver Span_bar_stub_engraver))
     (Staff . (,(once-maker 'VerticalAxisGroup) ,(event-maker 'bar-event 'BarLine))))
  #'() #'(elements)
  <<
    \new Staff { c'1 \bar "|" c'1 }
    \new Staff { c'1 \bar "|" c'1 }
  >>

%% The maker stands in for Beam_engraver.
\runEngravers "Spanner_break_forbid_engraver" \layout { }
  #`((Score . (,(columns) ,(tracer 'forbidBreak)))
     (Voice . (Spanner_break_forbid_engraver ,(span-maker 'beam-event 'Beam))))
  #'(breakable) #'()
  { c'8[ d'8 e'8] f'8 \override Beam.breakable = ##t g'8[ a'8] \revert Beam.breakable b'8[ c''8] d''8 }

\runEngravers "Staff_symbol_engraver, Staff_collecting_engraver" \layout { }
  #`((Score . (,(columns 'command) Staff_collecting_engraver ,(tracer 'stavesFound)))
     (Staff . (Staff_symbol_engraver))
     (Voice . (Note_heads_engraver)))
  #'(line-count) #'(staff-symbol)
  <<
    \new Staff { c'4 \stopStaff d'4 \startStaff e'4 \stopStaff \startStaff f'4 \startStaff g'4 }
    \new Staff { \stopStaff c'4 d'4 e'4 \startStaff f'4 g'4 }
  >>

\runEngravers "Tab_staff_symbol_engraver" \layout { }
  #`((Score . (,(columns 'command)))
     (Staff . (Staff_symbol_engraver Tab_staff_symbol_engraver)))
  #'(line-count) #'()
  <<
    \new Staff \with { stringTunings = #bass-tuning } { c'4 }
    \new Staff \with { stringTunings = #'() } { c'4 }
    \new Staff { c'4 }
  >>

\runEngravers "Stanza_number_engraver" \layout { }
  #`((Voice . (Stanza_number_engraver)))
  #'(text) #'()
  { \set stanza = "1." c'4 d'4 \set stanza = \markup \bold "2." e'4 \unset stanza f'4 \set stanza = "2." g'4 }

\runEngravers "System_start_delimiter_engraver" \layout { }
  #`((Score . (,(columns 'command) System_start_delimiter_engraver))
     (Staff . (Staff_symbol_engraver)))
  #'() #'(elements)
  << \new Staff { c'4 d'4 } \new Staff { c'4 d'4 } >>

\runEngravers "System_start_delimiter_engraver with a hierarchy"
  \layout { \context { \Score systemStartDelimiterHierarchy = #'(SystemStartBracket a SystemStartSquare b) } }
  #`((Score . (,(columns 'command) System_start_delimiter_engraver))
     (Staff . (Staff_symbol_engraver)))
  #'() #'(elements)
  << \new Staff { c'4 d'4 } \new Staff { c'4 d'4 } \new Staff { c'4 \stopStaff d'4 \startStaff e'4 } >>

\runEngravers "Tab_note_heads_engraver" \layout { }
  #`((TabVoice . (Tab_note_heads_engraver)))
  #'(text staff-position) #'()
  \new TabStaff { c'4 <e' g'>4 e'4\2 <c'\5 e'\4>4 \set TabStaff.minimumFret = #5 a4 <d' f' a'>4-1-2-3 }

\runEngravers "Text_engraver" \layout { }
  #`((Voice . (Text_engraver)))
  #'(text direction script-priority) #'()
  { c'4^"a"_"b"-"c" \override TextScript.script-priority = #7 d'4-"d"_"dd" \override TextScript.script-priority = #1/2 e'4-"e"^\markup \bold "f" }

#(ly:expect-warning "cannot find start of text spanner")
\runEngravers "Text_spanner_engraver" \layout { }
  #`((Voice . (Text_spanner_engraver)))
  #'() #'()
  { c'4\stopTextSpan d'4 }

%% Ties that find no second head: completing a tie needs Tie::set_head.
#(ly:expect-warning "unterminated tie")
#(ly:expect-warning "unterminated tie")
#(ly:expect-warning "unterminated tie")
\runEngravers "Tie_engraver" \layout { }
  #`((Voice . (Note_heads_engraver Tie_engraver ,(tracer 'tieMelismaBusy))))
  #'() #'()
  { c'4~ d'4 e'4 <f' a'>4~ g'4 \set tieWaitForNote = ##t c'4~ d'4 <e'~ g'>4 f'4 r4 }

#(ly:expect-warning "mid-measure time signature without \\partial")
#(ly:expect-warning "mid-measure time signature without \\partial")
#(ly:expect-warning "mid-measure time signature without \\partial")
\runEngravers "Time_signature_engraver" \layout { }
  #`((Score . (Timing_translator))
     (Staff . (Time_signature_engraver)))
  #'(time-signature break-visibility) #'()
  {
    c'1 \time 3/4 c'2. \time 4/4 c'4 \time 2/4 c'2
    \override Staff.TimeSignature.time-signature = #'(7 . 8) \time 3/8 c'4.
    \time 3/8 c'4. \set Staff.timeSignature = ##f c'4. \set Staff.timeSignature = #'(3 . 8) c'4.
  }

%% A polymetric time signature counts in the context whose timeSignature
%% it has set.
#(ly:expect-warning "conflicting measure length: 5/8")
#(ly:expect-warning "measure length in Timing context: 1")
#(ly:expect-warning "conflicting measure length: 3/8")
#(ly:expect-warning "measure length in Timing context: 1")
\runEngravers "Time_signature_engraver, polymetric" \layout { }
  #`((Score . (Timing_translator))
     (Staff . (Time_signature_engraver)))
  #'(time-signature) #'()
  { c'1 \context Staff \polymetric \time 5/8 c'1 \polymetric \time 3/8 c'1 }

\runEngravers "Tweak_engraver" \layout { }
  #`((Voice . (Note_heads_engraver Tweak_engraver ,(event-maker 'note-event 'Stem))))
  #'(color style font-size details thickness) #'()
  {
    \tweak color #red c'4 \tweak NoteHead.style #'cross d'4 \tweak Stem.thickness #3 e'4
    <\tweak details.foo #1 f' \tweak NoteHead.details.bar #2 \tweak Stem.details.baz #3 a'>4
    \tweak font-size #3 \tweak Stem.color #blue g'4
  }

%% A staff grouper: the maker stands in for Axis_group_engraver.
\runEngravers "Vertical_align_engraver" \layout { \context { \Score topLevelAlignment = ##f } }
  #`((Score . (,(columns 'command) Vertical_align_engraver ,(once-maker 'MetronomeMark)))
     (Staff . (,(once-maker 'VerticalAxisGroup) ,(once-maker 'TextScript))))
  #'() #'(elements staff-grouper)
  << \new Staff { c'4 d'4 } \new Staff { c'4 d'4 } >>

#(ly:expect-warning "Ignoring Vertical_align_engraver in VerticalAxisGroup")
#(ly:expect-warning "cannot claim outside-staff grob before creating staff grouper")
\runEngravers "Vertical_align_engraver in an axis group" \layout { \context { \Score topLevelAlignment = ##f hasAxisGroup = ##t } }
  #`((Score . (,(columns 'command) Vertical_align_engraver ,(once-maker 'MetronomeMark)))
     (Staff . (,(once-maker 'VerticalAxisGroup))))
  #'() #'(elements staff-grouper)
  { c'4 d'4 }

#(ly:expect-warning "no VoltaBracket to end")
\runEngravers "Volta_engraver" \layout { }
  #`((Score . (,(columns 'command) Volta_engraver)))
  #'() #'()
  {
    c'4 \set Score.repeatCommands = #'((volta #f)) d'4 \set Score.repeatCommands = #'() e'4
    % events of a trivial repeat are ignored
    \repeat volta 1 { f'4 \alternative { \volta 1 { g'4 } } }
  }

%% Stubs in the contexts between the bar lines of a span bar: the
%% Dynamics between the first two staves, and the Dynamics and the staff
%% without bar line between the last two.  (A stub below a bar line that
%% allows no span bar dies before it is announced, and would need the
%% system's Axis_group_interface::add_element.)
\runEngravers "Span_bar_stub_engraver" \layout { }
  #`((Score . (Span_bar_engraver Span_bar_stub_engraver ,aligner))
     (Staff . (,axis-grouper ,(event-maker 'bar-event 'BarLine)))
     (Dynamics . (,axis-grouper)))
  #'(allow-span-bar) #'(elements has-span-bar)
  <<
    \new Staff { c'1 \bar "|" c'1 \bar "|" c'1 }
    \new Dynamics { s1 s1 s1 }
    \new Staff { c'1 \bar "|" c'1 \bar "|" c'1 }
    \new Dynamics { s1 s1 s1 }
    \new Staff { c'1 c'1 c'1 }
    \new Staff { c'1 \bar "|" c'1 \bar "|" c'1 }
  >>
