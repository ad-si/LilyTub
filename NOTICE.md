# Notices

LilyTub is Copyright (C) 2026 Adrian Sieber and is licensed under the GNU
General Public License, version 3 or later (`LICENSE`).

It is a derivative work of the projects below: some of their files are
included unmodified, and much of LilyTub's Rust code is a port of their C,
C++ and Scheme code, made by translating it function by function. The
copyright of their authors extends to those ports. Each port names the
upstream files it follows in its module documentation.

## GNU LilyPond 2.26.0

<https://lilypond.org>

Copyright (C) 1996--2026 Han-Wen Nienhuys <hanwen@xs4all.nl>,
Jan Nieuwenhuizen <janneke@gnu.org>, and the other LilyPond authors listed
in [AUTHORS.md](AUTHORS.md).

Licensed under the GNU General Public License, version 3 or later, except:

- `crates/lilytub/data/ly/articulate.ly` (Copyright (C) 2008--2026 NICTA,
  by Peter Chubb) is licensed under the GNU General Public License,
  version 3 only.
- The Emmentaler fonts are dual-licensed under the GPL with a font
  exception and the SIL Open Font License 1.1; see
  `crates/lilytub/data/fonts/README.md`.

Derived from LilyPond:

- `crates/lilytub/data/scm`, `crates/lilytub/data/ly`,
  `crates/lilytub/data/ps` and `crates/lilytub/data/fonts`: LilyPond's
  files, unmodified, with their copyright notices, except
  `scm/lily/framework-krilla.scm` and `ly/lilytub-playback.ly`, which are
  LilyTub's.
- `crates/lilytub/grammar`: the grammar and semantic actions of
  `lily/parser.yy`.
- `crates/lilytub/src`: a port of LilyPond's C++ code (`lily/`, `flower/`),
  including its Cairo backend (`lily/cairo.cc`) on which the krilla backend
  is built.

## GNU Guile 3.0.11

<https://www.gnu.org/software/guile/>

Copyright (C) Free Software Foundation, Inc., and the Guile authors (see
Guile's `AUTHORS` and `THANKS`).

Licensed under the GNU Lesser General Public License, version 3 or later,
which permits distributing it under the GNU General Public License,
version 3 or later.

`crates/scheme` reimplements the parts of Guile that LilyPond uses, in
places as a port of Guile's code: the reader (`module/ice-9/read.scm`),
number parsing and arithmetic (`libguile/numbers.c`), `simple-format`
(`libguile/print.c`), sorting (`libguile/sort.c` and `quicksort.i.c`,
glibc's `qsort` adapted by Roland Orre), `(ice-9 format)` and
`(ice-9 pretty-print)`.

The complex division in `crates/scheme/src/number.rs` follows Guile's,
which is adapted from GNU libstdc++, which adapted it from f2c's libF77,
and is under this notice:

```text
Copyright 1990, 1991, 1992, 1993 by AT&T Bell Laboratories and Bellcore.

Permission to use, copy, modify, and distribute this software
and its documentation for any purpose and without fee is hereby
granted, provided that the above copyright notice appear in all
copies and that both that the copyright notice and this
permission notice and warranty disclaimer appear in supporting
documentation, and that the names of AT&T Bell Laboratories or
Bellcore or any of their entities not be used in advertising or
publicity pertaining to distribution of the software without
specific, written prior permission.

AT&T and Bellcore disclaim all warranties with regard to this
software, including all implied warranties of merchantability
and fitness.  In no event shall AT&T or Bellcore be liable for
any special, indirect or consequential damages or any damages
whatsoever resulting from loss of use, data or profits, whether
in an action of contract, negligence or other tortious action,
arising out of or in connection with the use or performance of
this software.
```

## GNU Bison

<https://www.gnu.org/software/bison/>

Copyright (C) 1984--2021 Free Software Foundation, Inc.

`crates/lalr` follows the rules by which Bison builds its LALR(1) tables,
and `crates/lilytub/src/parser/driver.rs` is a port of Bison's `yacc.c`
parser skeleton, which is licensed under the GNU General Public License,
version 3 or later, with the Bison exception.

## Pango 1.58

<https://gitlab.gnome.org/GNOME/pango>

Copyright (C) 1999, 2000, 2002, 2006 Red Hat Software.

Licensed under the GNU Library General Public License, version 2 or later.
`crates/lilytub/src/font/pango_itemize.rs` and `pango_description.rs` are
ports of `pango/itemize.c`, `pango/pango-script.c` and `pango/fonts.c`.

The script iterator of `pango/pango-script.c` is derived from ICU, and is
under this notice:

```text
icu/sources/common/usc_impl.c

**********************************************************************
  Copyright (C) 1999-2002, International Business Machines
  Corporation and others.  All Rights Reserved.
**********************************************************************

Permission is hereby granted, free of charge, to any person obtaining a
copy of this software and associated documentation files (the
"Software"), to deal in the Software without restriction, including
without limitation the rights to use, copy, modify, merge, publish,
distribute, and/or sell copies of the Software, and to permit persons
to whom the Software is furnished to do so, provided that the above
copyright notice(s) and this permission notice appear in all copies of
the Software and that both the above copyright notice(s) and this
permission notice appear in supporting documentation.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS
OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF
MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT
OF THIRD PARTY RIGHTS. IN NO EVENT SHALL THE COPYRIGHT HOLDER OR
HOLDERS INCLUDED IN THIS NOTICE BE LIABLE FOR ANY CLAIM, OR ANY SPECIAL
INDIRECT OR CONSEQUENTIAL DAMAGES, OR ANY DAMAGES WHATSOEVER RESULTING
FROM LOSS OF USE, DATA OR PROFITS, WHETHER IN AN ACTION OF CONTRACT,
NEGLIGENCE OR OTHER TORTIOUS ACTION, ARISING OUT OF OR IN CONNECTION
WITH THE USE OR PERFORMANCE OF THIS SOFTWARE.

Except as contained in this notice, the name of a copyright holder
shall not be used in advertising or otherwise to promote the sale, use
or other dealings in this Software without prior written authorization
of the copyright holder.
```

## Fontconfig 2.18.3

<https://www.freedesktop.org/wiki/Software/fontconfig/>

`crates/lilytub/src/font/font_config.rs` follows Fontconfig's matching and
sorting of fonts and the rules of its stock configuration;
`fc_lang_data.rs` and `fc_generic_data.rs` are generated from its
orthographies (`fc-lang/*.orth`) and generic family lists
(`fc-genericfamily/*.txt`). They are under this notice:

```text
Copyright © 2000,2001,2002,2003,2004,2006,2007 Keith Packard
Copyright © 2005 Patrick Lam
Copyright © 2007 Dwayne Bailey and Translate.org.za
Copyright © 2009 Roozbeh Pournader
Copyright © 2008,2009,2010,2011,2012,2013,2014,2015,2016,2017,2018,2019,2020 Red Hat, Inc.
Copyright © 2008 Danilo Šegan
Copyright © 2012 Google, Inc.


Permission to use, copy, modify, distribute, and sell this software and its
documentation for any purpose is hereby granted without fee, provided that
the above copyright notice appear in all copies and that both that
copyright notice and this permission notice appear in supporting
documentation, and that the name of the author(s) not be used in
advertising or publicity pertaining to distribution of the software without
specific, written prior permission.  The authors make no
representations about the suitability of this software for any purpose.  It
is provided "as is" without express or implied warranty.

THE AUTHOR(S) DISCLAIMS ALL WARRANTIES WITH REGARD TO THIS SOFTWARE,
INCLUDING ALL IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS, IN NO
EVENT SHALL THE AUTHOR(S) BE LIABLE FOR ANY SPECIAL, INDIRECT OR
CONSEQUENTIAL DAMAGES OR ANY DAMAGES WHATSOEVER RESULTING FROM LOSS OF USE,
DATA OR PROFITS, WHETHER IN AN ACTION OF CONTRACT, NEGLIGENCE OR OTHER
TORTIOUS ACTION, ARISING OUT OF OR IN CONNECTION WITH THE USE OR
PERFORMANCE OF THIS SOFTWARE.
```

## LLVM libc++ 21

<https://libcxx.llvm.org>

`crates/lilytub/src/cxx_sort.rs` is a port of libc++'s sorting and heap
algorithms. Part of the LLVM Project, under the Apache License v2.0 with
LLVM Exceptions (`crates/lilytub/LICENSE-LLVM.txt`).

## Fonts

The fonts in `crates/lilytub/data/fonts` are those of a LilyPond
installation: Emmentaler (LilyPond, GPL with font exception or OFL 1.1),
the URW base 35 fonts C059, Nimbus Sans and Nimbus Mono PS ((URW)++, AGPL 3
with an exception for documents), and TeX Gyre Cursor, Heros and Schola
(GUST e-foundry, GUST Font License). See
`crates/lilytub/data/fonts/README.md`, which lists the licences of each,
and the licence texts next to it.
