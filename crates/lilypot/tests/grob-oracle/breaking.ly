\version "2.26.0"

%% Oracle for break processing (System::pre_processing, break
%% substitution, Spanner::do_break_processing, Grob::fixup_refpoint, ...):
%% a Scheme engraver adds the grobs of breaking-common.scm to a score of
%% two lines, and the report of that file is printed after layout.
%%
%% Record with ./record.sh; the unit tests of crates/lilypot/src/grob
%% rebuild the grobs in a hand-made system and compare the report.

%% record.sh runs LilyPond in this directory.
#(load (string-append (getcwd) "/breaking-common.scm"))

#(define (Breaking_test_engraver context)
   (let ((step 0))
     (make-engraver
      ((process-music engraver)
       (let ((make-grob (lambda (alist)
                          (set-object-property! 'LilypotTestGrob 'translation-type? ly:grob-properties?)
                          (set-object-property! 'LilypotTestGrob 'is-grob? #t)
                          (ly:context-set-property! context 'LilypotTestGrob (ly:make-grob-properties alist))
                          (ly:engraver-make-grob engraver 'LilypotTestGrob '())))
             (command (ly:context-property context 'currentCommandColumn))
             (musical (ly:context-property context 'currentMusicalColumn)))
         (case step
           ((0) (breaking-step-0 make-grob command musical))
           ((1) (breaking-step-1 make-grob command musical)))
         (set! step (+ step 1)))))))

\paper {
  #(define (page-post-process layout pages)
     (let* ((lines (apply append (map (lambda (page) (ly:prob-property page 'lines)) pages)))
            (systems (filter ly:grob? (map (lambda (line) (ly:prob-property line 'system-grob)) lines))))
       (breaking-report (ly:grob-original (car systems)))))
}

\score {
  { c'1 \break d'1 }
  \layout {
    \context {
      \Score
      \consists #Breaking_test_engraver
    }
  }
}
