//! EPS images and embedded PostScript in the krilla backend: Ghostscript
//! converts them to one-page PDF documents, which krilla embeds as forms.

use std::collections::HashMap;
use std::sync::Arc;

use krilla::geom::Size;
use krilla::pdf::{Pdf, PdfDocument};
use lilytub_scheme::{R, Value, error, sym};

use super::{Matrix, PageOutputter};
use crate::scm::to_real;
use crate::warn;

impl Matrix {
    fn invert(&self) -> Option<Matrix> {
        let [a, b, c, d, e, f] = self.0;
        let det = a * d - b * c;
        if det == 0.0 || !det.is_finite() {
            return None;
        }
        let (ia, ib, ic, id) = (d / det, -b / det, -c / det, a / det);
        Some(Matrix([ia, ib, ic, id, -(ia * e + ic * f), -(ib * e + id * f)]))
    }
}

/// PostScript (EPS images and `embedded-ps`) converted to one-page PDF
/// documents by Ghostscript, for the whole document.  The same program
/// gives the same document, so that krilla embeds it only once.
#[derive(Default)]
pub(super) struct PsCache {
    documents: HashMap<Vec<u8>, Option<PdfDocument>>,
}

/// Why `ps_to_pdf` failed.
enum PsError {
    /// Ghostscript could not be run.
    NoGhostscript(String),
    /// Ghostscript failed to convert the program.
    Failed(String),
}

impl PsCache {
    /// The program converted to PDF, or `None` (after a warning) if
    /// Ghostscript failed on it.  If Ghostscript cannot be run at all,
    /// the file fails, as `ly:system` makes it fail in LilyPond, instead
    /// of giving a PDF file with graphics missing.
    fn get(&mut self, program: Vec<u8>) -> R<Option<PdfDocument>> {
        if let Some(doc) = self.documents.get(&program) {
            return Ok(doc.clone());
        }
        let doc = match ps_to_pdf(&program).and_then(|pdf| Pdf::new(pdf).map_err(|e| PsError::Failed(format!("{e:?}")))) {
            Ok(pdf) if pdf.pages().len() == 1 => Some(PdfDocument::new(Arc::new(pdf))),
            Ok(pdf) => {
                warn::warning(
                    &format!("cannot convert PostScript to PDF: Ghostscript made {} pages instead of one", pdf.pages().len()),
                    "",
                );
                None
            }
            Err(PsError::NoGhostscript(message)) => {
                warn::non_fatal_error(&format!("EPS images and embedded PostScript need Ghostscript: {message}"), "");
                return error::throw(sym!("ly-file-failed"), Value::NIL);
            }
            Err(PsError::Failed(message)) => {
                warn::warning(&format!("cannot convert PostScript to PDF: {message}"), "");
                None
            }
        };
        self.documents.insert(program, doc.clone());
        Ok(doc)
    }
}

/// Converts a PostScript program to PDF with Ghostscript.
fn ps_to_pdf(program: &[u8]) -> Result<Vec<u8>, PsError> {
    use std::io::Write;
    use std::process::{Command, Stdio};

    let args = [
        "-q",
        "-dSAFER",
        "-dBATCH",
        "-dNOPAUSE",
        "-sDEVICE=pdfwrite",
        // The version of the PDF files that krilla writes, which must not
        // be older than that of the embedded file.
        "-dCompatibilityLevel=1.7",
        "-dAutoRotatePages=/None",
        // Keep what the program prints out of the PDF.
        "-sstdout=%stderr",
        "-sOutputFile=-",
        "-",
    ];
    warn::debug_output(&format!("Converting PostScript to PDF: gs {}", args.join(" ")), true, "");
    let mut child = Command::new("gs")
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| PsError::NoGhostscript(format!("cannot run Ghostscript (gs): {e}")))?;
    let mut stdin = child.stdin.take().expect("piped stdin");
    let output = std::thread::scope(|scope| {
        // Written on another thread, so that neither process waits for
        // the other to read.
        let writer = scope.spawn(move || stdin.write_all(program));
        let output = child.wait_with_output();
        let _ = writer.join();
        output
    })
    .map_err(|e| PsError::Failed(format!("Ghostscript failed: {e}")))?;
    let log = String::from_utf8_lossy(&output.stderr);
    if !log.trim().is_empty() {
        warn::debug_output(log.trim_end(), true, "");
    }
    if !output.status.success() || !output.stdout.starts_with(b"%PDF-") {
        // The first line names the error; the rest is in the debug output.
        let first = log.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or_default();
        return Err(PsError::Failed(format!("Ghostscript failed ({}): {first}", output.status)));
    }
    Ok(output.stdout)
}

/// The bytes of a string from `ly:gulp-file`, which decodes files as
/// Latin-1; characters beyond Latin-1 (from strings in the input file)
/// are written as UTF-8, as the PS backend does.
fn latin1_bytes(s: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(s.len());
    for c in s.chars() {
        match u8::try_from(c) {
            Ok(b) => out.push(b),
            Err(_) => out.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes()),
        }
    }
    out
}

/// `BeginEPSF` and `EndEPSF` of ps/music-drawing-routines.ps, around an
/// EPS file, as `dump-eps` in output-ps.scm uses them.
const BEGIN_EPSF: &str = "/b4_Inc_state save def
/dict_count countdictstack def
/op_count count 1 sub def
userdict begin
/showpage { } def
0 setgray 0 setlinecap
1 setlinewidth 0 setlinejoin
10 setmiterlimit [ ] 0 setdash newpath
false setoverprint
";
const END_EPSF: &str = "count op_count sub {pop} repeat
countdictstack dict_count sub {end} repeat
b4_Inc_state restore
";

impl PageOutputter<'_, '_> {
    /// `eps-file`: the EPS image with its bounding box `bbox` scaled by
    /// `factor`, its lower left corner at the current point.  Ghostscript
    /// converts it to PDF, as `dump-eps` in output-ps.scm writes it into
    /// the PostScript output.
    pub(super) fn eps_file(&mut self, file_name: Value, contents: Value, bbox: Value, factor: Value) -> R<()> {
        let b: Vec<f64> = bbox.iter().map(|v| to_real(v, 0.0)).collect();
        let [x0, y0, x1, y1] = b[..] else { return Ok(()) };
        let (bw, bh) = (x1 - x0, y1 - y0);
        let Some(contents) = contents.with_str(latin1_bytes) else { return Ok(()) };
        if !(bw > 0.0 && bh > 0.0) {
            return Ok(());
        }
        let name = file_name.as_string().unwrap_or_default();
        let mut program = format!(
            "%!PS\n<< /PageSize [{bw} {bh}] >> setpagedevice\n{BEGIN_EPSF}{} {} translate\n{x0} {y0} {bw} {bh} rectclip\n%%BeginDocument: {name}\n",
            -x0, -y0
        )
        .into_bytes();
        program.extend_from_slice(&contents);
        program.extend_from_slice(format!("\n%%EndDocument\n{END_EPSF}showpage\n").as_bytes());
        let Some(doc) = self.ps.get(program)? else { return Ok(()) };
        let factor = to_real(factor, 1.0);
        let (x, y) = self.current;
        let Some(size) = Size::from_wh((bw * factor) as f32, (bh * factor) as f32) else { return Ok(()) };
        // The PDF page is y-down, user space y-up.
        self.surface.push_transform(&Matrix::new(1.0, 0.0, 0.0, -1.0, x, y + bh * factor).to_krilla());
        self.surface.draw_pdf_page(&doc, size, 0);
        self.surface.pop();
        Ok(())
    }

    /// `embedded-ps`: PostScript code run at the current point, in the
    /// coordinates and with the color of the PS backend, where staff
    /// spaces are the units.  Ghostscript converts it to a PDF page of the
    /// size of the page, which covers the page.
    pub(super) fn embedded_ps(&mut self, code: Value) -> R<()> {
        let Some(code) = code.with_str(latin1_bytes) else { return Ok(()) };
        let Some(inverse) = self.gs.ctm.invert() else { return Ok(()) };
        let (pw, ph) = self.settings.page_size;
        let Some(size) = Size::from_wh(pw as f32, ph as f32) else { return Ok(()) };
        // User space to the PDF page's space, which is y-up.
        let [a, b, c, d, e, f] = self.gs.ctm.0;
        let [red, green, blue, _] = self.gs.rgba.map(|v| v.clamp(0.0, 1.0));
        let (x, y) = self.current;
        let mut program = format!(
            "%!PS\n<< /PageSize [{pw} {ph}] >> setpagedevice\n[{a} {} {c} {} {e} {}] concat\n{red} {green} {blue} setrgbcolor\n{x} {y} moveto\n",
            -b,
            -d,
            ph - f
        )
        .into_bytes();
        program.extend_from_slice(&code);
        program.extend_from_slice(b"\nshowpage\n");
        let Some(doc) = self.ps.get(program)? else { return Ok(()) };
        self.surface.push_transform(&inverse.to_krilla());
        self.surface.draw_pdf_page(&doc, size, 0);
        self.surface.pop();
        Ok(())
    }
}
