#!/usr/bin/env python3
"""Generates Rust module skeletons for upstream's "interface" classes:
C++ classes that consist of static member functions operating on grobs
(Stem, Beam, Side_position_interface, …) and of Scheme callbacks.

For each selected header `lily/include/NAME.hh` a module
`crates/lilypot/src/layout/NAME.rs` is written with one function per
static member function and per Scheme callback.  Every body raises a
"not ported yet" error; porting a class means replacing the bodies with
ports of the code in the corresponding `.cc` file.  The skeletons give all
modules compilable signatures to call while they are ported in parallel.

Existing module files are never overwritten.

Usage: generate-skeletons.py UPSTREAM_DIR OUT_DIR HEADER...
"""

import pathlib
import re
import sys

# C++ type (after normalisation) -> Rust type, for parameters.
PARAM_TYPES = {
    "Grob *": "&'static Grob",
    "Item *": "Item",
    "Spanner *": "Spanner",
    "Paper_column *": "PaperColumn",
    "System *": "System",
    "Grob const *": "&'static Grob",
    "const Grob *": "&'static Grob",
    "Item const *": "Item",
    "Spanner const *": "Spanner",
    "Real": "f64",
    "double": "f64",
    "bool": "bool",
    "int": "i32",
    "long": "i64",
    "vsize": "usize",
    "size_t": "usize",
    "SCM": "Value",
    "Direction": "Direction",
    "Axis": "Axis",
    "Interval": "Interval",
    "Offset": "Offset",
    "Box": "Box",
    "Stencil": "Stencil",
    "Moment": "Moment",
    "Rational": "Rational",
    "Duration": "Duration",
    "Pitch": "Pitch",
    "std::string": "&str",
    "const std::string &": "&str",
    "std::string const &": "&str",
    "Output_def *": "&'static OutputDef",
    "Context *": "&'static Context",
    "Stream_event *": "&'static Prob",
    "Font_metric *": "&'static FontMetric",
    "Slice": "Slice",
    "Interval_t<int>": "Slice",
    "Drul_array<Grob *>": "Drul<Option<&'static Grob>>",
    "Drul_array<Interval>": "Drul<Interval>",
    "Drul_array<Real>": "Drul<f64>",
    "Drul_array<bool>": "Drul<bool>",
    "Skyline_pair": "SkylinePair",
    "Skyline": "Skyline",
    "Spring": "Spring",
    "Bezier": "Bezier",
}

# Return types that differ from the parameter mapping: pointers may be null.
RETURN_TYPES = {
    "void": "()",
    "Grob *": "Option<&'static Grob>",
    "Item *": "Option<Item>",
    "Spanner *": "Option<Spanner>",
    "Paper_column *": "Option<PaperColumn>",
    "System *": "Option<System>",
    "std::string": "String",
    "Font_metric *": "Option<&'static FontMetric>",
    "Output_def *": "Option<&'static OutputDef>",
    "Context *": "Option<&'static Context>",
    "Stream_event *": "Option<&'static Prob>",
}

RUST_KEYWORDS = {"type", "ref", "in", "match", "move", "box", "self", "where", "loop", "fn", "use", "mod", "final", "override", "abstract"}


def strip_comments(text: str) -> str:
    text = re.sub(r"/\*.*?\*/", "", text, flags=re.S)
    return re.sub(r"//[^\n]*", "", text)


def normalise(cxx: str) -> str:
    cxx = re.sub(r"\s+", " ", cxx).strip()
    cxx = cxx.replace(" &", " &").replace("* ", "*").replace(" *", " *")
    return cxx


def snake(name: str) -> str:
    return name if name not in RUST_KEYWORDS else name + "_"


def map_vector(inner: str, table: dict) -> str | None:
    inner = normalise(inner)
    if inner == "Grob *":
        return "&'static Grob"
    return table.get(inner) or PARAM_TYPES.get(inner)


def map_type(cxx: str, is_return: bool) -> str | None:
    cxx = normalise(cxx)
    m = re.fullmatch(r"(?:const )?std::vector<(.+)>(?: const)?(?: &)?", cxx)
    if m:
        inner = map_vector(m.group(1), PARAM_TYPES)
        if inner is None:
            return None
        return f"Vec<{inner}>" if is_return or not cxx.endswith("&") or cxx.startswith("std::vector") and "const" not in cxx else f"&[{inner}]"
    if is_return and cxx in RETURN_TYPES:
        return RETURN_TYPES[cxx]
    bare = re.sub(r"^const ", "", cxx)
    bare = re.sub(r" const &$| const$| &$", "", bare)
    return PARAM_TYPES.get(cxx) or PARAM_TYPES.get(bare)


def split_params(params: str) -> list[str]:
    parts, depth, current = [], 0, ""
    for c in params:
        if c in "<(":
            depth += 1
        elif c in ">)":
            depth -= 1
        if c == "," and depth == 0:
            parts.append(current)
            current = ""
        else:
            current += c
    if current.strip():
        parts.append(current)
    return [p.strip() for p in parts]


def parse_param(param: str, index: int) -> tuple[str, str | None, str]:
    """Returns (name, rust type or None, original text)."""
    original = normalise(param)
    param = re.sub(r"=.*$", "", param).strip()
    m = re.fullmatch(r"(.*?[\s\*&])(\w+)", param, flags=re.S)
    known = map_type(param, False)
    if known is not None or m is None:
        # No parameter name in the declaration.  By upstream's convention
        # the first grob is the one the function is about.
        name = "me" if index == 1 and known == "&'static Grob" else f"arg{index}"
        return (name, known, original)
    type_text, name = m.group(1), m.group(2)
    rust = map_type(type_text, False)
    if rust is None:
        return (f"arg{index}", None, original)
    return (snake(name), rust, original)


CLASS = re.compile(r"\b(?:class|struct)\s+(\w+)\s*(?:final\s*)?(?::[^{;]*)?\{", re.S)
STATIC = re.compile(r"\bstatic\s+([^;{}()]*?)\b(\w+)\s*\(([^;{}]*?)\)\s*;", re.S)
DECLARE_CB = re.compile(r"DECLARE_SCHEME_CALLBACK\s*\(\s*(\w+)\s*,\s*\(([^)]*)\)\s*\)")
MAKE_CB = re.compile(r'MAKE_(?:DOCUMENTED_)?SCHEME_CALLBACK(_WITH_OPTARGS)?\s*\(\s*(\w+)\s*,\s*(\w+)\s*,\s*"([^"]+)"\s*,\s*(\d+)(?:\s*,\s*(\d+))?', re.S)


def class_body(text: str, start: int) -> str:
    depth, i = 1, start
    while depth and i < len(text):
        depth += {"{": 1, "}": -1}.get(text[i], 0)
        i += 1
    return text[start : i - 1]


def main() -> None:
    upstream = pathlib.Path(sys.argv[1]) / "lily"
    out_dir = pathlib.Path(sys.argv[2])
    headers = sys.argv[3:]

    # Scheme names and arities of all callbacks, by (class, function).
    callbacks = {}
    for path in upstream.glob("*.cc"):
        for m in MAKE_CB.finditer(strip_comments(path.read_text(encoding="utf-8"))):
            optional = int(m.group(6)) if m.group(1) else 0
            callbacks[(m.group(2), m.group(3))] = (m.group(4), int(m.group(5)) - optional, optional, path.name)

    out_dir.mkdir(parents=True, exist_ok=True)
    report = []
    for header in headers:
        text = strip_comments((upstream / "include" / header).read_text(encoding="utf-8"))
        module = header.removesuffix(".hh").replace("-", "_")
        target = out_dir / f"{module}.rs"
        if target.exists():
            report.append(f"{header}: kept existing {target.name}")
            continue
        lines = []
        inits = []
        used_names = set()
        unmapped = 0
        sources = set()
        for cm in CLASS.finditer(text):
            cls = cm.group(1)
            body = class_body(text, cm.end())
            for sm in STATIC.finditer(body):
                ret_text, name, params_text = sm.groups()
                if "DECLARE" in ret_text or name in ("DECLARE_SCHEME_CALLBACK",):
                    continue
                ret = map_type(ret_text, True)
                params = [parse_param(p, i + 1) for i, p in enumerate(split_params(params_text))] if params_text.strip() not in ("", "void") else []
                rust_name = snake(name)
                while rust_name in used_names:
                    rust_name += "_"
                used_names.add(rust_name)
                signature_ok = ret is not None and all(p[1] is not None for p in params)
                cxx_decl = normalise(f"static {ret_text}{name} ({params_text})")
                if not signature_ok:
                    unmapped += 1
                    lines.append(f"// `{cls}::{name}`: `{cxx_decl}`")
                    lines.append("// TODO(port): the signature could not be translated automatically.")
                    lines.append("")
                    continue
                args = ", ".join(f"{n}: {t}" for n, t, _ in params)
                unused = ", ".join(n for n, _, _ in params)
                lines.append(f"/// `{cls}::{name}`: `{cxx_decl}`")
                lines.append(f"pub fn {rust_name}({args}) -> R<{ret}> {{")
                if unused:
                    lines.append(f"    let _ = ({unused});" if len(params) > 1 else f"    let _ = {unused};")
                lines.append(f'    unported("{cls}::{name}")')
                lines.append("}")
                lines.append("")
            for dm in DECLARE_CB.finditer(body):
                name = dm.group(1)
                argc = len(split_params(dm.group(2)))
                scheme = callbacks.get((cls, name))
                rust_name = snake(name)
                if rust_name in used_names:
                    # A static member function of the same name exists.
                    rust_name += "_callback"
                while rust_name in used_names:
                    rust_name += "_"
                used_names.add(rust_name)
                args = ", ".join(f"arg{i + 1}: Value" for i in range(argc))
                unused = ", ".join(f"arg{i + 1}" for i in range(argc))
                scheme_name = scheme[0] if scheme else None
                lines.append(f"/// `{cls}::{name}`, the Scheme callback" + (f" `{scheme_name}`" if scheme_name else " (not exported to Scheme)") + ".")
                lines.append(f"pub fn {rust_name}({args}) -> R {{")
                if argc:
                    lines.append(f"    let _ = ({unused});" if argc > 1 else f"    let _ = {unused};")
                lines.append(f'    unported("{cls}::{name}")')
                lines.append("}")
                lines.append("")
                if scheme:
                    scheme_name, required, optional, source = scheme
                    sources.add(source)
                    call_args = ", ".join(
                        f"a[{i}]" if i < required else f"a.get({i}).copied().unwrap_or(Value::UNDEFINED)" for i in range(required + optional)
                    )
                    inits.append(f'    prim!("{scheme_name}", {required}, {optional}, false, |a| {rust_name}({call_args}));')
        if not lines:
            report.append(f"{header}: nothing to generate")
            continue
        source_note = ", ".join(sorted(f"lily/{s}" for s in sources)) or f"lily/{header.removesuffix('.hh')}.cc"
        out = [
            f"//! Skeleton of {source_note} (lily/include/{header}), generated by",
            "//! `scripts/generate-skeletons.py`.  Replace the bodies with ports of the",
            "//! upstream code; keep the signatures unless upstream's cannot be expressed",
            "//! with them.",
            "",
            "#![allow(unused_imports)]",
            "",
            "use lilypot_scheme::{R, Value, prim, sym};",
            "",
            "use crate::layout::prelude::*;",
            "",
        ] + lines
        out += ["pub(crate) fn init() {"] + inits + ["}"]
        target.write_text("\n".join(out) + "\n", encoding="utf-8")
        report.append(f"{header}: {len(used_names)} functions, {unmapped} signatures to translate by hand")
    print("\n".join(report))


if __name__ == "__main__":
    main()
