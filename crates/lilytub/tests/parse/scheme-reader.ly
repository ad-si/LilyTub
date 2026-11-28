\version "2.26.0"

% Scheme embedded with # and $: what the reader reads, and where the
% LilyPond lexer continues afterwards.

#(define (show x) (write x) (newline))

% no delimiter is needed after booleans; other tokens run up to a
% delimiter, and { } are not delimiters
boolA = ##t}
boolB = ##false
#(show (list boolA boolB))
symA = #'foo}
#(show symA)
\layout { ragged-right = ##t}
\header { title = #"T"}
\paper { indent = #0}

% data of all kinds
strA = #"a\x41λ\n\"q\""
#(show strA)
numA = #-1.5e2
numB = #1/3
numC = #+5
numD = #.5
#(show (list numA numB numC numD #e1.5 #x1F #b-101 #i1/4))
chrA = #(list #\a #\space #\x41 #\101 #\( #\) #\nul #\ff)
#(show chrA)
kwA = #:key
#(show kwA)
vecA = #(vector 1 #(2 3) '#(4))
#(show vecA)
bvA = #(list #vu8(1 2) #u8(3) #*101 #s16(-1) #2((1 2) (3 4)) #f64(1.5))
#(show bvA)
dotA = #'(a . b)
dotB = #'(a . (b c))
dotC = #'(. a)
#(show (list dotA dotB dotC))
symB = #'#{a b}#
#(show symB)
symC = #'|x|
#(show symC)
symD = #'(1+ -a .b ... ->x)
#(show symD)
brA = #'[a (b) c]
#(show brA)
qA = #`(a ,(+ 1 2) ,@(list 4 5))
#(show qA)
sA = #(syntax->datum #'(s y))
#(show sA)

% comments inside Scheme
cmA = #'(1 #| block #| nested |# |# 2 #;3 4 ; line
  5)
#(show cmA)
cmB = #'(#!fold-case ABC #!no-fold-case DEF)
#(show cmB)
cmC = #'(#! scsh
  comment !# x)
#(show cmC)

% splicing with $@ and immediate $
#(define lst '(1 2))
splA = #(list $@lst)
#(show splA)
#(show $(+ 1 2))

% source properties of embedded lists
#(show (source-properties '(p q)))
#(show (source-properties
  '(r s)))
srcA = #'("x" (y))
#(show (source-properties srcA))
#(show (source-properties (cadr srcA)))

% LilyPond music inside Scheme inside LilyPond
musA = #(list #{ c'4 #} #{ d'4 #})
#(show (length musA))
#(show (ly:music? #{ { e'8 #(make-music 'SkipEvent) } #}))

% read errors: the lexer continues right after the #
errA = #(a . b c)
errB = #"abc\q"
errC = #\foo
errD = #(1 2]
errE = #)
errF = #q
#(show 'done)
