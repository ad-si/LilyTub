\version "2.26.0"

%% Oracle for the ledger lines of note heads in neighbouring columns, which
%% needs paper columns with ranks: a Scheme engraver hands the two columns
%% of the first time step to ledger-lines-report.
%%
%% Record with ./record.sh; the unit test of
%% crates/lilytub/src/layout/ledger_line_spanner.rs makes the columns by
%% hand and compares.

%% record.sh runs LilyPond in this directory.
#(load (string-append (getcwd) "/ledger-lines-common.scm"))

#(define ledger-lines-done #f)

#(define (ledger-lines-engraver context)
   (make-engraver
    ((process-music engraver)
     (if (not ledger-lines-done)
         (begin
           (set! ledger-lines-done #t)
           (ledger-lines-report (lambda (name) (ly:engraver-make-grob engraver name '()))
                                (ly:context-property context 'currentCommandColumn)
                                (ly:context-property context 'currentMusicalColumn)))))))

#(let* ((layout (ly:output-def-clone $defaultlayout))
        (score-def (ly:output-def-lookup layout 'Score)))
   (ly:output-def-set-variable! layout 'line-thickness 0.1)
   (ly:output-def-set-variable! layout 'staff-space 1.0)
   (ly:output-def-set-variable! layout 'blot-diameter 0.04)
   (ly:output-def-set-variable! layout 'Score
                                (ly:context-def-modify score-def (ly:make-context-mod `((consists ,ledger-lines-engraver)))))
   (ly:run-translator (make-music 'SkipEvent 'duration (ly:make-duration 2)) layout))
