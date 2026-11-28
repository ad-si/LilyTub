;;; Cluster_spanner_engraver: beacons, the spanners over them and where the
;;; spanners end.

(load (string-append (dirname (current-filename)) "/engraver-lib.inc"))

(ly:set-option 'warning-as-error #t)

(define (cluster-note octave step)
  (make-music 'ClusterNoteEvent 'duration (ly:make-duration 2) 'pitch (ly:make-pitch octave step)))
(define (note) (make-music 'NoteEvent 'duration (ly:make-duration 2) 'pitch (ly:make-pitch 0 0)))
(define (rest) (make-music 'RestEvent 'duration (ly:make-duration 2)))
(define (chord . ms) (make-music 'EventChord 'elements ms))
(define (seq . ms) (make-music 'SequentialMusic 'elements ms))
(define (set-in context sym val) (context-spec-music (make-property-set sym val) context))

;; Stands in for Rhythmic_column_engraver: a NoteColumn for the notes of a
;; time step (cluster notes have none).
(define (note-column-engraver context)
  (let ((notes #f))
    (make-engraver
     (listeners ((note-event engraver event) (set! notes #t)))
     ((process-music engraver)
      (if notes (ly:engraver-make-grob engraver 'NoteColumn '())))
     ((stop-translation-timestep engraver) (set! notes #f)))))

(define grobs '())
(define count 0)

;; Names the grob after its kind and the order of creation.
(define (label grob)
  (if (not (string? (ly:grob-property grob 'id #f)))
      (begin
        (set! count (+ count 1))
        (ly:grob-set-property! grob 'id (format #f "~a-~a" (grob::name grob) count))))
  (ly:grob-property grob 'id))

(define (label-or-false grob) (and (ly:grob? grob) (label grob)))

(define (report tag grob source)
  (if (memq (grob::name grob) '(ClusterSpanner ClusterSpannerBeacon NoteColumn))
      (begin
        (if (eq? tag 'new) (set! grobs (cons grob grobs)))
        (t tag (label grob) (and source (translator-string source))
           (show (ly:grob-property grob 'cause))
           (ly:grob-property grob 'positions #f)
           (label-or-false (ly:grob-parent grob X #f))))))

(define (step-engraver context)
  (make-engraver
   ((start-translation-timestep engraver)
    (t 'moment (show (ly:context-current-moment context))))))

(define (run-clusters music)
  (set! grobs '())
  (set! count 0)
  (run-engravers
   (bare-layout `((Score Timing_translator ,column-engraver ,step-engraver ,(recording-engraver report))
                  (Voice Cluster_spanner_engraver ,note-column-engraver)))
   music)
  (for-each
   (lambda (grob)
     (if (ly:spanner? grob)
         (t 'final (label grob)
            (label-or-false (ly:spanner-bound grob LEFT)) (label-or-false (ly:spanner-bound grob RIGHT))
            (map label (ly:grob-array->list (ly:grob-object grob 'columns))))))
   (reverse grobs))
  (newline))

(t (translator-summary 'Cluster_spanner_engraver))

;; One spanner over consecutive clusters; the extreme pitches of a chord
;; give the positions of its beacon.
(run-clusters (seq (cluster-note 0 0)
                   (chord (cluster-note 0 4) (cluster-note -1 2) (cluster-note 1 1))
                   (cluster-note 0 6)))

;; A single cluster: its beacon is both bounds.
(run-clusters (seq (cluster-note 0 3)))

;; A note column ends the spanner; a rest does not.
(run-clusters (seq (cluster-note 0 0) (cluster-note 0 1)
                   (note)
                   (cluster-note 0 2)
                   (rest)
                   (cluster-note 0 3) (cluster-note 0 4)
                   (note)))

;; Notes together with a cluster do not end it.
(run-clusters (seq (cluster-note 0 0)
                   (chord (cluster-note 0 1) (note))
                   (cluster-note 0 2)))

;; The position of middle C counts, if it is a number; a cluster note
;; without pitch sits on it.
(run-clusters (seq (set-in 'Staff 'middleCPosition 6)
                   (cluster-note 0 0)
                   (set-in 'Staff 'middleCPosition '())
                   (chord (cluster-note 0 1) (cluster-note 0 3))
                   (set-in 'Staff 'middleCPosition -6)
                   (chord (make-music 'ClusterNoteEvent 'duration (ly:make-duration 2)) (cluster-note 1 0))))

;; No clusters, no grobs.
(run-clusters (seq (note) (rest)))

(ly:set-option 'warning-as-error #f)
