;;;; This file is part of LilyTub, not of LilyPond.
;;;;
;;;; LilyTub is free software: you can redistribute it and/or modify
;;;; it under the terms of the GNU General Public License as published by
;;;; the Free Software Foundation, either version 3 of the License, or
;;;; (at your option) any later version.

;;;; The krilla backend (-dbackend=krilla): writes PDF files directly,
;;;; without Ghostscript, which only converts EPS images and embedded
;;;; PostScript.  The drawing is done in Rust
;;;; (crates/lilytub/src/krilla_backend.rs).

(define-module (lily framework-krilla))

(use-modules (lily))

(define-public output-stencils ly:krilla-output-stencils)

(define-public output-stencil ly:krilla-output-stencil)
