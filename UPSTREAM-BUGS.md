# LilyPond bugs that LilyTub keeps on purpose

LilyTub produces the same output as LilyPond 2.26.0, byte for byte (see
`make regression-diff`), so it also has LilyPond's bugs. The open LilyPond
issues below could be fixed in LilyTub, but fixing them would make its
output differ from LilyPond's, which is what LilyTub is tested against.
They should be fixed in LilyPond instead, and LilyTub will follow once it
tracks a LilyPond release that has the fix.

The list comes from a review of LilyPond's open issues
(<https://gitlab.com/lilypond/lilypond/-/issues>) in December 2026. It
covers the issues whose fix would clearly be an improvement: crashes,
wrong output, collisions, wrong diagnostics and regressions, not feature
requests or matters of taste.

**✓** means the example in the issue was typeset with both LilyPond 2.26.0
and LilyTub, and both gave the same SVG files and the same messages.
Issues without a mark were not compared this way, mostly because they
have no example that can be run as is; LilyTub ports the code involved,
so they are expected to behave the same.


## Wrong or spurious errors and warnings

Valid input that makes LilyPond report programming errors, cyclic dependencies or Scheme errors, or diagnostics that are missing, duplicated or misleading.

- [#1291](https://gitlab.com/lilypond/lilypond/-/issues/1291) R2 in single 4/4 measure produces "Object is not a markup." and "I am not spanned!" ✓
- [#4084](https://gitlab.com/lilypond/lilypond/-/issues/4084) Hidden BarLine during note yields programming error
- [#6171](https://gitlab.com/lilypond/lilypond/-/issues/6171) Cross-staff cyclic dependencies in polyphonic setting with accidental and script ✓
- [#6197](https://gitlab.com/lilypond/lilypond/-/issues/6197) Horizontal brackets across staff changes cause cyclic dependencies ✓
- [#6306](https://gitlab.com/lilypond/lilypond/-/issues/6306) Consecutive dynamics across staff change cause programming errors ✓
- [#6308](https://gitlab.com/lilypond/lilypond/-/issues/6308) Skip in grace with strict-note-spacing causes progerror and overlapping output ✓
- [#6372](https://gitlab.com/lilypond/lilypond/-/issues/6372) Unterminated beam causes intimidating programming errors ✓
- [#6390](https://gitlab.com/lilypond/lilypond/-/issues/6390) \breathe before skip is misplaced and causes programming error ✓
- [#6534](https://gitlab.com/lilypond/lilypond/-/issues/6534) `ly:page-turn-breaking` programming error ✓
- [#6598](https://gitlab.com/lilypond/lilypond/-/issues/6598) Cyclic dependencies with cross-staff beam + tie + script ✓
- [#3409](https://gitlab.com/lilypond/lilypond/-/issues/3409) Rehearsal marks in a separate context cause error messages ✓
- [#6838](https://gitlab.com/lilypond/lilypond/-/issues/6838) markuplist errors with empty stencils ✓
- [#3848](https://gitlab.com/lilypond/lilypond/-/issues/3848) Regression test 'arpeggio-no-staff-symbol.ly' generates a programming error
- [#1505](https://gitlab.com/lilypond/lilypond/-/issues/1505) `\bendAfter` not spanning line break properly ✓
- [#3470](https://gitlab.com/lilypond/lilypond/-/issues/3470) `\cueDuringWithClef` within \tuplet doesn't work correctly ✓
- [#6630](https://gitlab.com/lilypond/lilypond/-/issues/6630) When using \after and \articulate, LilyPond exits with a return code 1
- [#5389](https://gitlab.com/lilypond/lilypond/-/issues/5389) partcombine warns about unterminated slur
- [#6429](https://gitlab.com/lilypond/lilypond/-/issues/6429) Duplicated "unterminated tie" warnings for chords ✓
- [#6435](https://gitlab.com/lilypond/lilypond/-/issues/6435) Duplicated "unterminated tie" warnings for quoted voices ✓
- [#6545](https://gitlab.com/lilypond/lilypond/-/issues/6545) Variations on documented CueVoice usage produce warnings ✓
- [#6459](https://gitlab.com/lilypond/lilypond/-/issues/6459) Unnecessary mention of init.ly in error message ✓
- [#3062](https://gitlab.com/lilypond/lilypond/-/issues/3062) LP doesn't report unterminated ties that are left hanging at the end of input
- [#6457](https://gitlab.com/lilypond/lilypond/-/issues/6457) \tweak does no type checking ✓
- [#6149](https://gitlab.com/lilypond/lilypond/-/issues/6149) No error upon ly:relative-group-extent on bad refpoint ✓
- [#6490](https://gitlab.com/lilypond/lilypond/-/issues/6490) Cyclic dependencies not always detected for offset callbacks ✓
- [#1016](https://gitlab.com/lilypond/lilypond/-/issues/1016) Wrong absolute dimensions (negative global staff size or the like) should be detected and corrected
- [#1916](https://gitlab.com/lilypond/lilypond/-/issues/1916) lilypond should issue a warning regarding incorrect ligatures ✓
- [#3864](https://gitlab.com/lilypond/lilypond/-/issues/3864) Patch: Report an error instead of crashing when iteration encounters non-music.

## Accidentals

- [#1134](https://gitlab.com/lilypond/lilypond/-/issues/1134) Notes in different voices do not treat accidentals properly
- [#1552](https://gitlab.com/lilypond/lilypond/-/issues/1552) Style 'voice accidentals incorrectly typeset when two voices immediately preceded by different single voice ✓
- [#2810](https://gitlab.com/lilypond/lilypond/-/issues/2810) forced accidental is parenthesized under modern-cautionary style ✓
- [#3466](https://gitlab.com/lilypond/lilypond/-/issues/3466) Ties confuse modern accidental styles ✓
- [#4011](https://gitlab.com/lilypond/lilypond/-/issues/4011) Completion_heads_engraver should not repeat forced/cautionary accidentals
- [#4458](https://gitlab.com/lilypond/lilypond/-/issues/4458) dodecaphonic-no-repeat and grace notes ✓
- [#6479](https://gitlab.com/lilypond/lilypond/-/issues/6479) Wrong bar numbering and accidentals after partial alternative ✓
- [#2235](https://gitlab.com/lilypond/lilypond/-/issues/2235) \partcombine: accidental reminders of first part lost ✓

## Quoting and cue notes

- [#1191](https://gitlab.com/lilypond/lilypond/-/issues/1191) Repeating accidentals after \cueDuring ✓
- [#1515](https://gitlab.com/lilypond/lilypond/-/issues/1515) Subdivided beams are disregarded with `\cueDuring` ✓
- [#3448](https://gitlab.com/lilypond/lilypond/-/issues/3448) `\cueDuring` doesn't handle manual beams correctly ✓
- [#4484](https://gitlab.com/lilypond/lilypond/-/issues/4484) Percent repeat grobs are not printed in cues ✓
- [#6164](https://gitlab.com/lilypond/lilypond/-/issues/6164) Quoting quoted material fails ✓
- [#6531](https://gitlab.com/lilypond/lilypond/-/issues/6531) slashed grace notes lose slash in `\cueDuring` ✓

## Part combiner

- [#896](https://gitlab.com/lilypond/lilypond/-/issues/896) When used after \tag, \partcombine may fail to print notes
- [#1677](https://gitlab.com/lilypond/lilypond/-/issues/1677) Partcombine solo detected too late (missing/extra rests) ✓
- [#1823](https://gitlab.com/lilypond/lilypond/-/issues/1823) Partcombine does not pick up quoted notes
- [#4095](https://gitlab.com/lilypond/lilypond/-/issues/4095) Partcombiner loses differing absolute dynamics ✓
- [#5142](https://gitlab.com/lilypond/lilypond/-/issues/5142) partcombine can't handle simultaneous hairpins
- [#6140](https://gitlab.com/lilypond/lilypond/-/issues/6140) Incorrect glissandi with \partCombine ✓
- [#6729](https://gitlab.com/lilypond/lilypond/-/issues/6729) `\partCombine` doesn't properly work with trill spanners ✓

## Repeats and alternatives

- [#6606](https://gitlab.com/lilypond/lilypond/-/issues/6606) `\repeat volta` with alternatives fails with multiple staves ✓
- [#6834](https://gitlab.com/lilypond/lilypond/-/issues/6834) Not all time-signature properties are restored between alternatives ✓
- [#6145](https://gitlab.com/lilypond/lilypond/-/issues/6145) Unfold tremolos such as c1:8 ✓

## Multi-measure rests, clusters, ottavas

- [#3567](https://gitlab.com/lilypond/lilypond/-/issues/3567) MMR split at line break ✓
- [#4633](https://gitlab.com/lilypond/lilypond/-/issues/4633) MMR wrong glyph ✓
- [#6378](https://gitlab.com/lilypond/lilypond/-/issues/6378) Polymeter causes wrong multi-measure rest shape ✓
- [#6353](https://gitlab.com/lilypond/lilypond/-/issues/6353) Wrong cross-staff clusters across line breaks ✓
- [#6354](https://gitlab.com/lilypond/lilypond/-/issues/6354) Issues with clusters and multi-measure rests ✓
- [#6633](https://gitlab.com/lilypond/lilypond/-/issues/6633) Per-voice ottavas cause certain clefs to be ignored ✓

## Completion, measure grouping and other engravers

- [#2769](https://gitlab.com/lilypond/lilypond/-/issues/2769) Completion_heads_engraver garbles output with implicit temporary voices ✓
- [#6496](https://gitlab.com/lilypond/lilypond/-/issues/6496) Measure_grouping_engraver does not support partial measures ✓
- [#6588](https://gitlab.com/lilypond/lilypond/-/issues/6588) Measure_counter_engraver and skipTypesetting ✓
- [#1543](https://gitlab.com/lilypond/lilypond/-/issues/1543) skipTypesetting doesn't behave well on its margins ✓
- [#6704](https://gitlab.com/lilypond/lilypond/-/issues/6704) `Separating_line_group_engraver` mishandles skips starting music ✓

## Figured bass

- [#1594](https://gitlab.com/lilypond/lilypond/-/issues/1594) In figured bass, _ direction indicator does not work
- [#4363](https://gitlab.com/lilypond/lilypond/-/issues/4363) invalid figured bass on grace note ✓
- [#6552](https://gitlab.com/lilypond/lilypond/-/issues/6552) Figured bass: brackets detached from figures ✓

## Lyrics

- [#1157](https://gitlab.com/lilypond/lilypond/-/issues/1157) Ended Lyrics add extra space between notes
- [#1354](https://gitlab.com/lilypond/lilypond/-/issues/1354) associatedVoice fails for second syllable ✓
- [#2821](https://gitlab.com/lilypond/lilypond/-/issues/2821) Lyric extender lines and rests after line break
- [#3521](https://gitlab.com/lilypond/lilypond/-/issues/3521) lyrics/extenders alignment with chords shouldn't depend on note input order
- [#6183](https://gitlab.com/lilypond/lilypond/-/issues/6183) Lyric extenders too long if  preceding a grace ✓
- [#6297](https://gitlab.com/lilypond/lilypond/-/issues/6297) showLastLength, lyrics and ties ✓
- [#6933](https://gitlab.com/lilypond/lilypond/-/issues/6933) Lyric extenders do not terminate on skipped notes ✓
- [#2819](https://gitlab.com/lilypond/lilypond/-/issues/2819) \auto-footnote does not work in lyrics ✓

## Ancient notation and tablature

- [#315](https://gitlab.com/lilypond/lilypond/-/issues/315) Porrectus is rendered incorrectly if last interval is a second ✓
- [#1379](https://gitlab.com/lilypond/lilypond/-/issues/1379) augmentum in Gregorian notation compromises layout and is applied to wrong (groups of) notes ✓
- [#2829](https://gitlab.com/lilypond/lilypond/-/issues/2829) Tied note in TabStaff is displayed if inside a chord which starts a glissando ✓
- [#6122](https://gitlab.com/lilypond/lilypond/-/issues/6122) Tablature note heads superimposed randomly ✓
- [#6865](https://gitlab.com/lilypond/lilypond/-/issues/6865) Automatic tabulature calculations no longer work properly with monotonically decreasing string pitches. ✓

## Other wrong output

- [#6034](https://gitlab.com/lilypond/lilypond/-/issues/6034) \parenthesize treats KeySignature and KeyCancellation separately ✓
- [#6810](https://gitlab.com/lilypond/lilypond/-/issues/6810) `\change` gets handled before `\breathe` ✓
- [#6426](https://gitlab.com/lilypond/lilypond/-/issues/6426) #@ with list of scores ignores the first one ✓
- [#1089](https://gitlab.com/lilypond/lilypond/-/issues/1089) DynamicTextSpanner not printed
- [#1128](https://gitlab.com/lilypond/lilypond/-/issues/1128) Text pedal mark not closed at music end ✓
- [#5538](https://gitlab.com/lilypond/lilypond/-/issues/5538) bendAfter broken by chords ✓
- [#5539](https://gitlab.com/lilypond/lilypond/-/issues/5539) TextSpanner: left text incorrectly influences dashes ✓

## Properties and tweaks that have no or the wrong effect

- [#1789](https://gitlab.com/lilypond/lilypond/-/issues/1789) \tweak does not work for changing control-points of any but the first tie in chorded notes
- [#3426](https://gitlab.com/lilypond/lilypond/-/issues/3426) \omit Dots acts like \hide Dots ✓
- [#4837](https://gitlab.com/lilypond/lilypond/-/issues/4837) \omit dynamic occupies space ✓
- [#6125](https://gitlab.com/lilypond/lilypond/-/issues/6125) tweaking Y-offset for Fingering in FingeringColumn has no effect ✓
- [#6142](https://gitlab.com/lilypond/lilypond/-/issues/6142) Tweaking X-offset partially fails for MetronomeMark ✓
- [#6452](https://gitlab.com/lilypond/lilypond/-/issues/6452) MetronomeMark does not react on break-visibility ✓
- [#6453](https://gitlab.com/lilypond/lilypond/-/issues/6453) LyricHyphen/LyricSpace.minimum-length does not work, must use minimum-distance instead ✓
- [#6721](https://gitlab.com/lilypond/lilypond/-/issues/6721) Can't change size of dotted rest with `\tweak` ✓
- [#6408](https://gitlab.com/lilypond/lilypond/-/issues/6408) Tremolo Beam does not react for Beam.gap-count ✓
- [#5385](https://gitlab.com/lilypond/lilypond/-/issues/5385) Misaligned final bar lines with `\magnifyStaff` ✓
- [#6549](https://gitlab.com/lilypond/lilypond/-/issues/6549) \magnifyStaff does not scale Slur.positions ✓
- [#6756](https://gitlab.com/lilypond/lilypond/-/issues/6756) Wrong output with magnifyStaff and changes of fontSize ✓
- [#6296](https://gitlab.com/lilypond/lilypond/-/issues/6296) Scaling of parentheses with font size ✓
- [#6651](https://gitlab.com/lilypond/lilypond/-/issues/6651) Accidentals not included in staff highlight ✓
- [#6730](https://gitlab.com/lilypond/lilypond/-/issues/6730) `\staffHighlight` fails with tempo indication and whole bar rest ✓
- [#6876](https://gitlab.com/lilypond/lilypond/-/issues/6876) `strict-grace-spacing` ignores accidentals ✓

## Page breaking and page layout

- [#2962](https://gitlab.com/lilypond/lilypond/-/issues/2962) account for markup-system-spacing when filling pages ✓
- [#3378](https://gitlab.com/lilypond/lilypond/-/issues/3378) accounting problem in page breaking ✓
- [#4285](https://gitlab.com/lilypond/lilypond/-/issues/4285) `blank-page-penalty` parameter is not checked if `systems-per-page` is set ✓
- [#6196](https://gitlab.com/lilypond/lilypond/-/issues/6196) system-per-page prevents breaking markup lists ✓
- [#2968](https://gitlab.com/lilypond/lilypond/-/issues/2968) -dpreview cuts off vertically
- [#6407](https://gitlab.com/lilypond/lilypond/-/issues/6407) Very tall system gets compressed in \markup \score ✓
- [#6942](https://gitlab.com/lilypond/lilypond/-/issues/6942) Bracket bar lines get cut off in frenched score ✓
- [#2876](https://gitlab.com/lilypond/lilypond/-/issues/2876) SpanBar at linebreak disappears when between \stopStaff and \startStaff ✓
- [#3822](https://gitlab.com/lilypond/lilypond/-/issues/3822) \auto-footnote numbers clash with ext when using 'lots' of footnotes ✓
- [#6358](https://gitlab.com/lilypond/lilypond/-/issues/6358) Label shouldn't get factored into its own bookpart ✓

## Regressions

- [#6067](https://gitlab.com/lilypond/lilypond/-/issues/6067) MetronomeMark influences TupletBracket style ✓
- [#6120](https://gitlab.com/lilypond/lilypond/-/issues/6120) Regression: slur causes collision between scripts ✓
- [#6201](https://gitlab.com/lilypond/lilypond/-/issues/6201) Regression: overlapping time signature and note with grace skip before bar line ✓
- [#6448](https://gitlab.com/lilypond/lilypond/-/issues/6448) Bad slur direction chosen with slur continuing from monophony to polyphony ✓
- [#6495](https://gitlab.com/lilypond/lilypond/-/issues/6495) slurred chords incorrectly drop dots ✓
- [#6506](https://gitlab.com/lilypond/lilypond/-/issues/6506) clip-systems emits no eps-files anymore ✓
- [#6551](https://gitlab.com/lilypond/lilypond/-/issues/6551) Cross-staff glissando over page break causes bad vertical spacing ✓

## Beams, slurs and ties, cross-staff

- [#555](https://gitlab.com/lilypond/lilypond/-/issues/555) cross-staff ties do not work ✓
- [#3415](https://gitlab.com/lilypond/lilypond/-/issues/3415) Weird Stems with beam::align-with-broken-parts and beam::slope-like-broken-parts
- [#5001](https://gitlab.com/lilypond/lilypond/-/issues/5001) Beam disappears with TupletNumber.avoid-slur = #'outside ✓
- [#5026](https://gitlab.com/lilypond/lilypond/-/issues/5026) \crossStaff mangles all grace note flags ✓
- [#5432](https://gitlab.com/lilypond/lilypond/-/issues/5432) Beamlet of broken Beam is too long
- [#6307](https://gitlab.com/lilypond/lilypond/-/issues/6307) Strange beam ending on \stopStaff with \magnifyStaff ✓
- [#6869](https://gitlab.com/lilypond/lilypond/-/issues/6869) beam subdivision issues with mid-bar line break ✓
- [#4892](https://gitlab.com/lilypond/lilypond/-/issues/4892) parentheses around accent on a cross-staff note are not rendered correctly ✓
- [#5239](https://gitlab.com/lilypond/lilypond/-/issues/5239) cross-staff slurs: 'positions' property buggy ✓
- [#5542](https://gitlab.com/lilypond/lilypond/-/issues/5542) cross-staff slur hides text in eps backend ✓
- [#6599](https://gitlab.com/lilypond/lilypond/-/issues/6599) Cross-staff slur continuation missing when staff is removed ✓

## Collisions: ties and slurs

- [#356](https://gitlab.com/lilypond/lilypond/-/issues/356) collision slur/stems+notehead in polyphony ✓
- [#397](https://gitlab.com/lilypond/lilypond/-/issues/397) collision pitchedTrill and tie ✓
- [#458](https://gitlab.com/lilypond/lilypond/-/issues/458) Ties from different voices must be handled on the staff level to avoid clashes with notes ✓
- [#582](https://gitlab.com/lilypond/lilypond/-/issues/582) slur and tie start in (almost) same spot ✓
- [#590](https://gitlab.com/lilypond/lilypond/-/issues/590) Ties can collide with augmentation dots ✓
- [#596](https://gitlab.com/lilypond/lilypond/-/issues/596) collision tuplet number and slur ✓
- [#757](https://gitlab.com/lilypond/lilypond/-/issues/757) Slurs should not collide with ledger lines ✓
- [#796](https://gitlab.com/lilypond/lilypond/-/issues/796) Slurs should not collide with accidentals
- [#1411](https://gitlab.com/lilypond/lilypond/-/issues/1411) Piano phrasing slur collision with lyrics ✓
- [#1642](https://gitlab.com/lilypond/lilypond/-/issues/1642) Tuplet bracket collides with slur
- [#2605](https://gitlab.com/lilypond/lilypond/-/issues/2605) Collision of multiple slurs (appogiatura + regular)
- [#2775](https://gitlab.com/lilypond/lilypond/-/issues/2775) Grace note beam collides with tie, slur, or phrasing slur
- [#2842](https://gitlab.com/lilypond/lilypond/-/issues/2842) slur crosses phrasing slur ✓
- [#3906](https://gitlab.com/lilypond/lilypond/-/issues/3906) fingering collides with phrasing slur
- [#5313](https://gitlab.com/lilypond/lilypond/-/issues/5313) Slur collision with trill spanner ✓
- [#5379](https://gitlab.com/lilypond/lilypond/-/issues/5379) Collision: Slur/Script/TupletBracket ✓
- [#6424](https://gitlab.com/lilypond/lilypond/-/issues/6424) Slur crosses double dots ✓
- [#6425](https://gitlab.com/lilypond/lilypond/-/issues/6425) Slurs starting on dotted notes collide when slope is steep ✓
- [#6445](https://gitlab.com/lilypond/lilypond/-/issues/6445) Slur collides with note head ✓
- [#6639](https://gitlab.com/lilypond/lilypond/-/issues/6639) Broken slur collides with key signature ✓
- [#6749](https://gitlab.com/lilypond/lilypond/-/issues/6749) Grace slur collides with accent ✓
- [#6878](https://gitlab.com/lilypond/lilypond/-/issues/6878) appoggiatura and acciaccatura slurs collide with down stems ✓

## Collisions: dynamics, hairpins, marks

- [#721](https://gitlab.com/lilypond/lilypond/-/issues/721) Dynamics can collide with notes when applied to cross-staff voices ✓
- [#1725](https://gitlab.com/lilypond/lilypond/-/issues/1725) DynamicTextSpanner collides with DynamicText ✓
- [#2908](https://gitlab.com/lilypond/lilypond/-/issues/2908) Cross-staff arpeggios and dynamics collide ✓
- [#4300](https://gitlab.com/lilypond/lilypond/-/issues/4300) Hairpin clash ✓
- [#4432](https://gitlab.com/lilypond/lilypond/-/issues/4432) \tempo collision with cross staff beam ✓
- [#4581](https://gitlab.com/lilypond/lilypond/-/issues/4581) Immediately subsequent DynamicTextSpanners collide at line break ✓
- [#6063](https://gitlab.com/lilypond/lilypond/-/issues/6063) collision between hairpin and text spanner if 'outside-staff-priority is set ✓
- [#6688](https://gitlab.com/lilypond/lilypond/-/issues/6688) Tempo marking doesn't avoid cross-staff slur ✓
- [#6940](https://gitlab.com/lilypond/lilypond/-/issues/6940) Hairpin collides with repeat bar line
- [#2960](https://gitlab.com/lilypond/lilypond/-/issues/2960) collision: system-separator and rehearsal mark

## Collisions: notes, accidentals, rests, beams

- [#22](https://gitlab.com/lilypond/lilypond/-/issues/22) collision tuplet number and staff with increased spacing ✓
- [#39](https://gitlab.com/lilypond/lilypond/-/issues/39) collision flag notehead with polyphony ✓
- [#428](https://gitlab.com/lilypond/lilypond/-/issues/428) collision avoidance fails sometimes with simultaneous voices ✓
- [#931](https://gitlab.com/lilypond/lilypond/-/issues/931) Collision: arpeggios collide with other voices
- [#2194](https://gitlab.com/lilypond/lilypond/-/issues/2194) Beams from different voices collide ✓
- [#2197](https://gitlab.com/lilypond/lilypond/-/issues/2197) collision between beams and rests ✓
- [#2324](https://gitlab.com/lilypond/lilypond/-/issues/2324) 2 arpeggioBrackets overlap ✓
- [#2630](https://gitlab.com/lilypond/lilypond/-/issues/2630) strict-grace-spacing = ##t leads to clashes with noteheads, stems	and other musical objects ✓
- [#2802](https://gitlab.com/lilypond/lilypond/-/issues/2802) NoteColumn interleaves with KeySignature of other Staff ✓
- [#2890](https://gitlab.com/lilypond/lilypond/-/issues/2890) Fingering collision and wrong order in polyphonic passage without explicit orientation ✓
- [#3043](https://gitlab.com/lilypond/lilypond/-/issues/3043) Avoiding collisions involving full-bar rests ✓
- [#3219](https://gitlab.com/lilypond/lilypond/-/issues/3219) collision between espressivo and ledger line/note head ✓
- [#3243](https://gitlab.com/lilypond/lilypond/-/issues/3243) Increased tuplet number font size causes collision ✓
- [#3766](https://gitlab.com/lilypond/lilypond/-/issues/3766) Accidental clashes with Tuplet Number ✓
- [#3881](https://gitlab.com/lilypond/lilypond/-/issues/3881) staccato overlaping on staff line ✓
- [#5020](https://gitlab.com/lilypond/lilypond/-/issues/5020) Grace notes obscure ledger lines ✓
- [#5135](https://gitlab.com/lilypond/lilypond/-/issues/5135) PercentRepeat with small 'slope causes collisions ✓
- [#5354](https://gitlab.com/lilypond/lilypond/-/issues/5354) Overlap of key signature and first note ✓
- [#5546](https://gitlab.com/lilypond/lilypond/-/issues/5546) Almost-synchronous accidental makes the first one collide ✓
- [#6113](https://gitlab.com/lilypond/lilypond/-/issues/6113) Voice follower collides with accidentals ✓
- [#6212](https://gitlab.com/lilypond/lilypond/-/issues/6212) Glissando crosses arpeggio ✓
- [#6250](https://gitlab.com/lilypond/lilypond/-/issues/6250) Fingering on cross-staff note collides with other objects ✓
- [#6497](https://gitlab.com/lilypond/lilypond/-/issues/6497) Tuplet causes collision of accidental with preceding note ✓
- [#6641](https://gitlab.com/lilypond/lilypond/-/issues/6641) markLengthOn pushes notes with ledger lines ✓
- [#6812](https://gitlab.com/lilypond/lilypond/-/issues/6812) Ledger lines of horizontal Script do not avoid ledger lines of NoteHead ✓
- [#6872](https://gitlab.com/lilypond/lilypond/-/issues/6872) Fingering numbers too close to tremolo slash in stem ✓
- [#6897](https://gitlab.com/lilypond/lilypond/-/issues/6897) Collisions involving `ChoirStaff` and `StaffGroup` brackets ✓
- [#6966](https://gitlab.com/lilypond/lilypond/-/issues/6966) \rhythm markup: augmentation dot collides with flag ✓

## Overflow and missing extents

- [#2965](https://gitlab.com/lilypond/lilypond/-/issues/2965) mid-bar \newSpacingSection leads to collisions ✓
- [#6128](https://gitlab.com/lilypond/lilypond/-/issues/6128) Footnote marks not included in skylines/extents ✓
- [#6570](https://gitlab.com/lilypond/lilypond/-/issues/6570) Long VoltaBracket text overflows ✓
- [#6742](https://gitlab.com/lilypond/lilypond/-/issues/6742) Tuplet bracket protrudes into right margin ✓

## MIDI and articulate.ly

- [#1662](https://gitlab.com/lilypond/lilypond/-/issues/1662) midi & pdf disagree with conflicting tempo-changes ✓
- [#3838](https://gitlab.com/lilypond/lilypond/-/issues/3838) midiInstrument sometimes appear twice in the MIDI output ✓
- [#1749](https://gitlab.com/lilypond/lilypond/-/issues/1749) `\articulate` doesn't support partially tied chords ✓
- [#3428](https://gitlab.com/lilypond/lilypond/-/issues/3428) `articulate.ly` generates incorrect tempo ✓
- [#3696](https://gitlab.com/lilypond/lilypond/-/issues/3696) articulate.ly with \grace leaves \time in mid-measure, so bar checks fail
- [#3975](https://gitlab.com/lilypond/lilypond/-/issues/3975) articulate.ly: incorrect MIDI output for ornaments with accidents
- [#4391](https://gitlab.com/lilypond/lilypond/-/issues/4391) Articulate.ly: \barNumberCheck gives inconsistent results when using acciaccatura ✓
- [#5431](https://gitlab.com/lilypond/lilypond/-/issues/5431) articulate.ly  introduces wrong musical content not present in the input ✓
- [#6152](https://gitlab.com/lilypond/lilypond/-/issues/6152) Articulate.ly messes up drum rolls with articulations and slurs ✓
- [#6864](https://gitlab.com/lilypond/lilypond/-/issues/6864) articulate.ly, \prall notes "ring through" ✓

## Fonts

- [#6943](https://gitlab.com/lilypond/lilypond/-/issues/6943) Relative font directories broken with "-o dir"

## Not in this list

- Issues where LilyPond crashes, hangs or fails outright have no LilyPond
  output to match, so LilyTub may handle them differently: #6040 (ties
  between omitted note heads) is fixed in LilyTub, and LilyTub does not
  crash on #3374, #6654 and #6805. #6875 (hang with an infinite
  `beam-eps`) and #6363 (`ly:one-page-breaking` with
  `ragged-last-bottom`, for which the krilla backend writes a page
  millions of points high) are still open in LilyTub. On #3374 and #6805
  LilyTub reports a bare Scheme error instead of a helpful message.
- Issues that only concern LilyPond's Cairo or Ghostscript PDF output
  (#6162, #6505, #6516, #6632, #6867), its tools (midi2ly, musicxml2ly,
  lilypond-book, convert-ly), its build, documentation, website or the
  Windows port, its `scheme-sandbox` (#6565; LilyTub has no Scheme
  REPL), and memory-safety crashes in its C++ code (#6313, #6649).
- Issues that no longer reproduce with LilyPond 2.26.0 (#3852, #6419,
  #6696).

