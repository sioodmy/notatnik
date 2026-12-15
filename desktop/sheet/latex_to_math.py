"""Translate GLM-OCR outputs (Text & Formula LaTeX) into Kartka blocks & SymPy math."""

import re
import unicodedata

from math_engine import CONSTANTS, FUNCTIONS, SHORT_UNITS, calculate

# Polish / English natural math keywords recognized by math_engine
MATH_KEYWORDS = {
    "in",
    "w",
    "from",
    "od",
    "to",
    "do",
    "for",
    "dla",
    "on",
    "na",
    "int",
    "integral",
    "calka",
    "całka",
    "lim",
    "limit",
    "granica",
    "sum",
    "suma",
    "prod",
    "iloczyn",
    "plot",
    "wykres",
    "solve",
    "rozwiaz",
    "rozwiąż",
    "diff",
    "pochodna",
    "uprosc",
    "uprość",
    "dx",
    "dy",
    "dz",
    "dt",
    "ds",
    "du",
    "dv",
    "dr",
    "dtheta",
    "dphi",
}

GREEK_MAP = {
    "alpha": "alpha",
    "beta": "beta",
    "gamma": "gamma",
    "Gamma": "Gamma",
    "delta": "delta",
    "Delta": "Delta",
    "epsilon": "epsilon",
    "varepsilon": "epsilon",
    "zeta": "zeta",
    "eta": "eta",
    "theta": "theta",
    "vartheta": "theta",
    "Theta": "Theta",
    "kappa": "kappa",
    "lambda": "lambda",
    "Lambda": "Lambda",
    "mu": "mu",
    "nu": "nu",
    "xi": "xi",
    "pi": "pi",
    "Pi": "Pi",
    "rho": "rho",
    "varrho": "rho",
    "sigma": "sigma",
    "Sigma": "Sigma",
    "tau": "tau",
    "phi": "phi",
    "varphi": "phi",
    "Phi": "Phi",
    "chi": "chi",
    "psi": "psi",
    "Psi": "Psi",
    "omega": "omega",
    "Omega": "Omega",
    "infty": "oo",
}

UNICODE_GREEK = {
    "α": "alpha",
    "β": "beta",
    "γ": "gamma",
    "Γ": "Gamma",
    "δ": "delta",
    "Δ": "Delta",
    "ε": "epsilon",
    "ζ": "zeta",
    "η": "eta",
    "θ": "theta",
    "Θ": "Theta",
    "κ": "kappa",
    "λ": "lambda",
    "Λ": "Lambda",
    "ν": "nu",
    "ξ": "xi",
    "π": "pi",
    "Π": "Pi",
    "ρ": "rho",
    "σ": "sigma",
    "Σ": "Sigma",
    "τ": "tau",
    "φ": "phi",
    "ϕ": "phi",
    "Φ": "Phi",
    "χ": "chi",
    "ψ": "psi",
    "Ψ": "Psi",
    "ω": "omega",
}

KNOWN_UNITS = set(SHORT_UNITS.keys()) | {
    k for k in CONSTANTS if k not in ("pi", "e", "i", "j", "oo", "inf")
}

# Pure math function tokens that can take an unparenthesized argument in LaTeX (e.g. \sin x)
UNARY_LATEX_FNS = (
    "arcsin",
    "arccos",
    "arctan",
    "asinh",
    "acosh",
    "atanh",
    "sinh",
    "cosh",
    "tanh",
    "sin",
    "cos",
    "tan",
    "cot",
    "sec",
    "csc",
    "ln",
    "log",
    "exp",
    "det",
)

FN_RENAME = {
    "arcsin": "asin",
    "arccos": "acos",
    "arctan": "atan",
    "tg": "tan",
    "ctg": "cot",
    "sh": "sinh",
    "ch": "cosh",
    "th": "tanh",
}

SUBSCRIPT_CHARS = "₀₁₂₃₄₅₆₇₈₉₊₋"
SUPERSCRIPT_CHARS = "⁰¹²³⁴⁵⁶⁷⁸⁹⁺⁻"
SCRIPT_DIGITS = str.maketrans(SUBSCRIPT_CHARS + SUPERSCRIPT_CHARS, "0123456789+-" * 2)
OCR_SLASH_COMMAND = r"(?<![\w/])/(?=(?:int|sum|prod|lim|sqrt|[dtc]?frac)(?![A-Za-z]))"
TEX_MARKUP = re.compile(r"\\(?:[A-Za-z]+|[()[\]])|\$[^$\n]+\$|∫|" + OCR_SLASH_COMMAND)
RAW_FORMULA_SYNTAX = re.compile(r"^int(?:$|[_^]|\s)|[_^]\s*\{")
NUMBER_WITH_UNIT = re.compile(
    r"\d\s*(?:kOhm|MOhm|mOhm|ohm|[kMm]?Ω|kHz|MHz|GHz|Hz|mH|[uµμ]H|[uµμ]F|nF|pF|mA|[uµμ]A|kA|mV|kV|mW|kW|km/h|m/s|V|A|W|N|J)\b"
)


def clean_ocr_raw(text):
    """Remove model wrapper tokens, markdown code fences, and zero-width artifacts."""
    if not text:
        return ""
    s = str(text)
    s = re.sub(r"<\|[^|]+\|>", "", s)
    s = s.replace("\r\n", "\n").replace("\r", "\n")
    s = re.sub(r"^```(?:latex|tex|math|markdown|text)?\s*\n?", "", s.strip(), flags=re.I)
    s = re.sub(r"\n?```\s*$", "", s.strip())
    # Drop zero-width / BOM characters
    s = re.sub(r"[\u200b-\u200f\ufeff]", "", s)
    return s.strip()


def _skip_ws(s, i):
    while i < len(s) and s[i].isspace():
        i += 1
    return i


def _read_group(s, i):
    """Read a braced `{...}` group, or a single LaTeX command/char, returning (content, next_idx)."""
    i = _skip_ws(s, i)
    if i >= len(s):
        return "", i
    if s[i] == "{":
        depth = 1
        j = i + 1
        while j < len(s) and depth > 0:
            if s[j] == "\\" and j + 1 < len(s):
                j += 2
                continue
            if s[j] == "{":
                depth += 1
            elif s[j] == "}":
                depth -= 1
            j += 1
        return s[i + 1 : j - 1] if depth == 0 else s[i + 1 :], j
    if s[i] == "\\":
        j = i + 1
        while j < len(s) and s[j].isalpha():
            j += 1
        if j == i + 1 and j < len(s):
            j += 1
        return s[i:j], j
    return s[i], i + 1


def _strip_outer_math_delimiters(s):
    s = s.strip()
    changed = True
    while changed:
        changed = False
        for a, b in (("$$", "$$"), (r"\[", r"\]"), (r"\(", r"\)"), ("$", "$")):
            if s.startswith(a) and s.endswith(b) and len(s) > len(a) + len(b):
                inner = s[len(a) : -len(b)].strip()
                # Only unwrap single `$` if there isn't another `$` splitting two formulas
                if a == "$" and "$" in inner:
                    continue
                s = inner
                changed = True
                break
        m = re.fullmatch(
            r"\\begin\{(equation\*?|align\*?|aligned|gather\*?|displaymath|math)\}([\s\S]*)\\end\{\1\}",
            s,
        )
        if m:
            s = m.group(2).strip()
            changed = True
    return s


def _parse_matrix_body(body):
    rows = []
    row_split = r"\\\\" if r"\\" in body else r"\n"
    for raw_row in re.split(row_split, body):
        raw_row = raw_row.strip()
        if not raw_row:
            continue
        cells = []
        for cell in raw_row.split("&"):
            cell = cell.strip()
            if re.fullmatch(r"[+-]?\d+(?:\{,\}|,)\d+", cell):
                cell = cell.replace("{,}", ".").replace(",", ".")
            cells.append(latex_to_math(cell))
        rows.append("[" + ", ".join(cells) + "]")
    return "[" + ", ".join(rows) + "]"


def _replace_environments(s):
    # Systems of equations: \begin{cases} ... \end{cases}
    def repl_cases(m):
        body = m.group(1)
        lines = []
        for row in re.split(r"\\\\|\n", body):
            row = row.replace("&", " ").strip().rstrip(",;")
            if row:
                lines.append(row)
        return ", ".join(lines)

    s = re.sub(
        r"\\begin\{cases\}([\s\S]*?)\\end\{cases\}",
        repl_cases,
        s,
    )

    # Augmented matrices: \left[\begin{array}{cc|c} ... \end{array}\right]
    s = re.sub(
        r"(?:\\left\s*\[\s*)?\\begin\{array\}\s*\{[clr|]+\}([\s\S]*?)"
        r"\\end\{array\}(?:\s*\\right\s*\])?",
        lambda m: _parse_matrix_body(m.group(1)),
        s,
    )

    # Determinants: \begin{vmatrix} ... \end{vmatrix}
    s = re.sub(
        r"\\begin\{vmatrix\}([\s\S]*?)\\end\{vmatrix\}",
        lambda m: f"det {_parse_matrix_body(m.group(1))}",
        s,
    )

    # Matrices: bmatrix, pmatrix, matrix, Bmatrix, smallmatrix
    s = re.sub(
        r"\\begin\{(?:b|p|B|small)?matrix\}([\s\S]*?)\\end\{(?:b|p|B|small)?matrix\}",
        lambda m: _parse_matrix_body(m.group(1)),
        s,
    )
    return s


def _replace_command_2arg(s, names, builder):
    """Replace 2-argument LaTeX commands like \\frac{a}{b} with nested brace support."""
    pat = re.compile(r"\\(?:" + "|".join(names) + r")(?![A-Za-z])")
    while True:
        m = pat.search(s)
        if not m:
            return s
        a, pos = _read_group(s, m.end())
        b, end = _read_group(s, pos)
        replacement = builder(a, b)
        s = s[: m.start()] + replacement + s[end:]


def _replace_sqrt(s):
    pat = re.compile(r"\\sqrt(?![A-Za-z])")
    while True:
        m = pat.search(s)
        if not m:
            return s
        pos = _skip_ws(s, m.end())
        root_n = None
        if pos < len(s) and s[pos] == "[":
            close = s.find("]", pos + 1)
            if close != -1:
                root_n = s[pos + 1 : close].strip()
                pos = close + 1
        arg, end = _read_group(s, pos)
        arg_m = latex_to_math(arg)
        if root_n:
            rep = f"({arg_m})^(1/({latex_to_math(root_n)}))"
        else:
            rep = f"sqrt({arg_m})"
        s = s[: m.start()] + rep + s[end:]


def _unwrap_text_wrappers(s):
    """Unwrap \\mathrm{...}, \\text{...}, \\operatorname{...}, \\mathbf{...}, etc."""
    pat = re.compile(
        r"\\(?:mathrm|text|textrm|textbf|textit|mathsf|mathbf|mathit|operatorname|rm|bf)(?![A-Za-z])"
    )
    while True:
        m = pat.search(s)
        if not m:
            return s
        inner, end = _read_group(s, m.end())
        s = s[: m.start()] + " " + inner + " " + s[end:]


def _handle_derivative_frac(num, den):
    """Recognize \\frac{d}{dx}, \\frac{d^2}{dx^2}, \\frac{dy}{dx}, \\frac{d^2 y}{dt^2}."""
    n = num.strip()
    d = den.strip()
    # \frac{d}{dx} or \frac{d^2}{dx^2}
    m_op = re.fullmatch(r"d(?:\s*\^\s*\{?(\d+)\}?)?", n)
    m_den = re.fullmatch(r"d\s*([A-Za-z])(?:\s*\^\s*\{?(\d+)\}?)?", d)
    if m_op and m_den:
        ord_n = m_op.group(1)
        var = m_den.group(1)
        return f"d^{ord_n}/d{var}^{ord_n} " if ord_n else f"d/d{var} "
    # \frac{dy}{dx} or \frac{d^2 y}{dt^2}
    m_num_fn = re.fullmatch(r"d(?:\s*\^\s*\{?([123])\}?)?\s*([A-Za-z])", n)
    if m_num_fn and m_den:
        ord_n = int(m_num_fn.group(1) or "1")
        fn = m_num_fn.group(2)
        var = m_den.group(1)
        primes = "'" * ord_n
        return f"{fn}{primes}({var})"
    num_m = latex_to_math(n)
    den_m = latex_to_math(d)
    # Keep simple unit ratios like km/h or m/s clean without extra parens
    if num_m in ("km", "m", "rad") and den_m in ("h", "s"):
        return f"{num_m}/{den_m}"
    return f"({num_m})/({den_m})"


def _normalize_integrals_sums_limits(s):
    # A bounded integral can resemble a capital S. Require both indices and a differential.
    s = re.sub(r"^S(?=\s*_\s*\{[^{}]+\}\s*\^\s*\{[^{}]+\}.+\bd\s*[A-Za-z]\s*(?:=\s*\??)?$)", r"\\int", s)
    s = s.replace("∫", r"\int ")
    s = re.sub(r"\\int\s*\\(?:no)?limits\b", r"\\int", s)
    s = re.sub(
        rf"(?<=\\int)\s*([{SUBSCRIPT_CHARS}]+)",
        lambda m: "_{" + m[1].translate(SCRIPT_DIGITS) + "}",
        s,
    )
    s = re.sub(
        rf"\s*([{SUPERSCRIPT_CHARS}]+)",
        lambda m: "^{" + m[1].translate(SCRIPT_DIGITS) + "}",
        s,
    )

    def read_bound(pos):
        pos = _skip_ws(s, pos)
        number = re.match(r"[+−-]?(?:\d+(?:\.\d+)?|\\infty)", s[pos:])
        if number:
            return number[0], pos + number.end()
        return _read_group(s, pos)

    # Keep an incomplete pair of bounds in the expression so it cannot be evaluated as an indefinite integral.
    def parse_int(m):
        pos = m.end()
        lo = hi = None
        for _ in range(2):
            pos = _skip_ws(s, pos)
            if lo is None and pos < len(s) and s[pos] == "_":
                lo, pos = read_bound(pos + 1)
            elif hi is None and pos < len(s) and s[pos] == "^":
                hi, pos = read_bound(pos + 1)
            else:
                break
        if lo is None and hi is None:
            # GLM-OCR sometimes omits the underscore before a numeric lower limit.
            m_missing = re.match(r"([+−-]?(?:\d+(?:\.\d+)?|\\infty))\s*\^", s[pos:])
            if m_missing:
                lo = m_missing[1]
                hi, pos = read_bound(pos + m_missing.end())
        return lo, hi, pos

    while True:
        m = re.search(r"\\int(?![A-Za-z])", s)
        if not m:
            break
        lo, hi, pos = parse_int(m)
        if lo and hi:
            lo_m = latex_to_math(lo).replace(" ", "")
            hi_m = latex_to_math(hi).replace(" ", "")
            rep = f"int_{lo_m}^{hi_m} "
        elif lo is not None or hi is not None:
            rep = "int"
            pos = m.end()
        else:
            rep = "int "
        s = s[: m.start()] + rep + s[pos:]

    # \lim_{x \to 0}
    while True:
        m = re.search(r"\\lim(?![A-Za-z])", s)
        if not m:
            break
        pos = _skip_ws(s, m.end())
        if pos < len(s) and s[pos] == "_":
            sub, pos = _read_group(s, pos + 1)
            sub_m = re.sub(r"\\(?:to|rightarrow)", "->", sub)
            sub_m = latex_to_math(sub_m)
            sub_m = re.sub(r"\s*->\s*", "->", sub_m)
            s = s[: m.start()] + f"lim {sub_m} " + s[pos:]
        else:
            s = s[: m.start()] + "lim " + s[pos:]

    # \sum_{k=1}^{\infty} and \prod_{k=1}^{5}
    for cmd, out_cmd in (("sum", "sum"), ("prod", "prod")):
        while True:
            m = re.search(rf"\\{cmd}(?![A-Za-z])", s)
            if not m:
                break
            pos = m.end()
            lo = hi = None
            for _ in range(2):
                pos = _skip_ws(s, pos)
                if pos < len(s) and s[pos] == "_":
                    lo, pos = _read_group(s, pos + 1)
                elif pos < len(s) and s[pos] == "^":
                    hi, pos = _read_group(s, pos + 1)
                else:
                    break
            if lo and hi and "=" in lo:
                var, start = lo.split("=", 1)
                var_m = latex_to_math(var).replace(" ", "")
                start_m = latex_to_math(start).replace(" ", "")
                hi_m = latex_to_math(hi).replace(" ", "")
                s = s[: m.start()] + f"{out_cmd} {var_m}={start_m}..{hi_m} " + s[pos:]
            else:
                s = s[: m.start()] + f"{out_cmd} " + s[pos:]
    return s


def _normalize_powers_and_subscripts(s):
    # Prime notation: y^{\prime\prime} -> y'', y^{\prime} -> y'
    s = re.sub(r"\^\{\s*\\prime\s*\\prime\s*\\prime\s*\}", "'''", s)
    s = re.sub(r"\^\{\s*\\prime\s*\\prime\s*\}", "''", s)
    s = re.sub(r"\^\{\s*\\prime\s*\}", "'", s)
    s = re.sub(r"\\prime", "'", s)

    # Transpose: ^{\top} / ^{T}
    s = re.sub(r"\^\{\s*(?:\\top|T)\s*\}", "^T", s)
    s = re.sub(r"\^\s*\\top\b", "^T", s)

    # Degree: ^{\circ} -> °
    s = re.sub(r"\^\{\s*\\circ\s*\}", "°", s)
    s = re.sub(r"\^\s*\\circ\b", "°", s)

    def _fmt_exp(exp):
        e = exp.strip()
        return f"^{e}" if re.fullmatch(r"[A-Za-z0-9]+", e) else f"^({e})"

    # Convert \sin^{2}(x) or \sin^2 x -> (sin(x))^2
    fn_alt = "|".join(UNARY_LATEX_FNS)
    s = re.sub(
        rf"\\({fn_alt})\s*\^\s*\{{([^}}]+)\}}\s*\(([^()]+)\)",
        lambda m: f"({FN_RENAME.get(m.group(1), m.group(1))}({m.group(3)})){_fmt_exp(m.group(2))}",
        s,
    )
    s = re.sub(
        rf"\\({fn_alt})\s*\^\s*(\d+)\s*\(([^()]+)\)",
        lambda m: f"({FN_RENAME.get(m.group(1), m.group(1))}({m.group(3)}))^{m.group(2)}",
        s,
    )
    s = re.sub(
        rf"\\({fn_alt})\s*\^\s*\{{([^}}]+)\}}\s*([A-Za-z])(?![A-Za-z])",
        lambda m: f"({FN_RENAME.get(m.group(1), m.group(1))}({m.group(3)})){_fmt_exp(m.group(2))}",
        s,
    )
    s = re.sub(
        rf"\\({fn_alt})\s*\^\s*(\d+)\s*([A-Za-z])(?![A-Za-z])",
        lambda m: f"({FN_RENAME.get(m.group(1), m.group(1))}({m.group(3)}))^{m.group(2)}",
        s,
    )

    # \log_{10}(x) -> log10(x), \log_{2}(x) -> log2(x)
    s = re.sub(r"\\log\s*_\s*\{?\s*10\s*\}?", "log10", s)
    s = re.sub(r"\\log\s*_\s*\{?\s*2\s*\}?", "log2", s)

    # Replace remaining ^{...} with ^(...) (or ^2 for simple single token)
    while True:
        idx = s.find("^{")
        if idx == -1:
            break
        inner, end = _read_group(s, idx + 1)
        inner_clean = inner.strip()
        if re.fullmatch(r"[A-Za-z0-9]+", inner_clean):
            rep = f"^{inner_clean}"
        else:
            rep = f"^({inner_clean})"
        s = s[:idx] + rep + s[end:]

    # Replace _{...} subscripts on identifiers (e.g. R_{1} -> R_1, U_{we} -> U_we)
    # Preserve `int_lo^hi` already normalized above
    def repl_sub(m):
        base = m.group(1)
        tail = re.sub(r"\s+", "", m.group(2))
        if base == "int":
            return m.group(0)
        if re.fullmatch(r"[A-Za-z0-9]+", tail):
            return f"{base}_{tail}"
        return f"{base}_{tail}"

    s = re.sub(r"([A-Za-z])\s*_\s*\{([^{}]+)\}", repl_sub, s)
    return s


def _normalize_units_and_symbols(s):
    # Replace \left| ... \right| with abs(...)
    s = re.sub(r"\\left\s*\|([^|]+)\\right\s*\|", r"abs(\1)", s)
    s = re.sub(r"\\left\s*([(\[{])", r"\1", s)
    s = re.sub(r"\\right\s*([)\]}])", r"\1", s)
    s = re.sub(r"\\(?:big|Big|bigg|Bigg)[lr]?\s*", "", s)

    # Formatting / spacing commands
    s = re.sub(r"\\(?:,|;|!|:|quad|qquad|enspace|thinspace|medspace|thickspace| )", " ", s)
    s = re.sub(r"\\(?:displaystyle|textstyle|scriptstyle|limits|nolimits)", " ", s)

    # Operators
    s = re.sub(r"\\(?:cdot|times|ast)(?![A-Za-z])", " * ", s)
    s = re.sub(r"\\div(?![A-Za-z])", " / ", s)
    s = re.sub(r"\\parallel(?![A-Za-z])", " || ", s)
    s = re.sub(r"\\angle(?![A-Za-z])", " ∠ ", s)
    s = re.sub(r"\\(?:to|rightarrow)(?![A-Za-z])", " -> ", s)
    s = re.sub(r"\\(?:Rightarrow|implies)(?![A-Za-z])", " = ", s)
    s = re.sub(r"\\approx(?![A-Za-z])", " = ", s)
    s = s.replace(r"\{", "(").replace(r"\}", ")")

    # Electrical & SI units BEFORE generic Greek replacement so \mu F -> uF, k \Omega -> kOhm!
    s = re.sub(r"\bk\s*\\Omega\b", "kOhm", s)
    s = re.sub(r"\bM\s*\\Omega\b", "MOhm", s)
    s = re.sub(r"\bG\s*\\Omega\b", "GOhm", s)
    s = re.sub(r"\bm\s*\\Omega\b", "mOhm", s)
    s = re.sub(r"\\Omega(?![A-Za-z])", "ohm", s)
    s = re.sub(r"\\mu\s*([FVHAsm])\b", r"u\1", s)
    s = re.sub(r"\\mu\s*\\Omega\b", "uOhm", s)

    # Greek commands
    for tex_name, py_name in GREEK_MAP.items():
        s = re.sub(rf"\\{tex_name}(?![A-Za-z])", f" {py_name} ", s)

    # Known LaTeX function names
    for fn in UNARY_LATEX_FNS:
        target = FN_RENAME.get(fn, fn)
        s = re.sub(rf"\\{fn}(?![A-Za-z])", f" {target} ", s)
    for extra in ("tg", "ctg", "sh", "ch", "th"):
        s = re.sub(rf"\\{extra}(?![A-Za-z])", f" {FN_RENAME[extra]} ", s)

    # Unicode normalization for math symbols
    s = (
        s.replace("−", "-")
        .replace("–", "-")
        .replace("—", "-")
        .replace("×", "*")
        .replace("·", "*")
        .replace("⋅", "*")
        .replace("÷", "/")
        .replace("∥", "||")
        .replace("∞", "oo")
        .replace("²", "^2")
        .replace("³", "^3")
        .replace("⁴", "^4")
        .replace("⁻¹", "^(-1)")
        .replace("µ", "u")
        .replace("μ", "u")
        .replace("kΩ", "kOhm")
        .replace("MΩ", "MOhm")
        .replace("GΩ", "GOhm")
        .replace("mΩ", "mOhm")
        .replace("Ω", "ohm")
    )
    for ch, name in UNICODE_GREEK.items():
        if ch in s:
            s = s.replace(ch, f" {name} ")

    # Collapse `k ohm` -> `kOhm`, `m A` -> `mA`, `u F` -> `uF`, `m H` -> `mH`, `k Hz` -> `kHz`
    s = re.sub(r"\bk\s+ohm\b", "kOhm", s)
    s = re.sub(r"\bM\s+ohm\b", "MOhm", s)
    s = re.sub(r"\bG\s+ohm\b", "GOhm", s)
    s = re.sub(r"\bm\s+ohm\b", "mOhm", s)
    s = re.sub(r"\b([munpkMG])\s+(V|A|F|H|W|Hz|s|m|J|N|Pa|T)\b", r"\1\2", s)

    # Collapse `d x` / `d t` at end of integral expressions -> `dx` / `dt`
    if re.match(r"^int(?:_|\s)", s):
        s = re.sub(r"(?<=[\s)\da-zA-Z])\s*d\s*([A-Za-z])(?=\s*(?:$|[=]|from\b|od\b|in\b))", r" d\1", s)
    return s


def _parenthesize_bare_functions(s):
    """Turn `sin x`, `cos 2x`, `ln x`, `exp -2t` into `sin(x)`, `cos(2*x)`, etc."""
    fn_names = (
        "asin",
        "acos",
        "atan",
        "asinh",
        "acosh",
        "atanh",
        "sinh",
        "cosh",
        "tanh",
        "sin",
        "cos",
        "tan",
        "cot",
        "sec",
        "csc",
        "ln",
        "log10",
        "log2",
        "log",
        "exp",
        "sqrt",
    )
    pat = re.compile(
        r"\b(" + "|".join(fn_names) + r")\s+(?!\()([+-]?(?:\d+(?:\.\d+)?\s*\*?\s*)?[A-Za-z_]\w*(?:\^\(?-?\d+\)?)?|\d+(?:\.\d+)?)"
    )
    # Apply repeatedly for chained cases like `sin cos x`
    for _ in range(3):
        nxt = pat.sub(r"\1(\2)", s)
        if nxt == s:
            break
        s = nxt
    return s


def _fix_implicit_mul_and_units(s):
    # Glue number + known unit cleanly when separated by space: `4 kOhm` -> `4kOhm`, `12 V` -> `12V`, `10 mH` -> `10mH`
    unit_list = sorted(KNOWN_UNITS, key=len, reverse=True)
    # Only glue multi-char units or uppercase SI units (V, A, W, J, N, F, H, C, T, K, Pa, Wb) directly,
    # to avoid accidentally gluing `5 x` or `2 t` or `3 m` when `m` might be a variable mass!
    safe_glue_units = [u for u in unit_list if len(u) >= 2 or u in ("V", "A", "W", "J", "N", "F", "H", "C", "T", "K")]
    safe_pat = "|".join(re.escape(u) for u in safe_glue_units)
    s = re.sub(rf"(\d+(?:\.\d+)?)\s+({safe_pat})\b", r"\1\2", s)

    # Collapse `5 x` -> `5x` (never after ^ or _ such as `int_0^3 x^2` or `d^2/dx^2 x^4`)
    s = re.sub(
        r"(?<![\^_A-Za-z0-9.])(\d+(?:\.\d+)?)\s+([A-Za-z])(?![A-Za-z])",
        lambda m: m.group(0) if m.group(2) in ("w",) else f"{m.group(1)}{m.group(2)}",
        s,
    )

    # Insert `*` between two adjacent single-letter variables separated by whitespace (`I R` -> `I * R`, `a x` -> `a * x`)
    # Avoid touching `d x` (already collapsed), `x dx`, `x in`, `x to`, `x from`, or after `int`/`lim`/`d/dx`
    tokens = s.split()
    if len(tokens) >= 2:
        out = [tokens[0]]
        for tok in tokens[1:]:
            prev = out[-1]
            prev_is_single = bool(re.fullmatch(r"[A-Za-z](?:_[A-Za-z0-9]+)?(?:\^[A-Za-z0-9()+-]+)?", prev))
            tok_is_single = bool(re.fullmatch(r"[A-Za-z](?:_[A-Za-z0-9]+)?(?:\^[A-Za-z0-9()+-]+)?", tok))
            prev_is_num_var = bool(re.fullmatch(r"\d+(?:\.\d+)?[A-Za-z](?:\^[A-Za-z0-9()+-]+)?", prev))
            if (prev_is_single or prev_is_num_var) and tok_is_single:
                if prev.lower() not in MATH_KEYWORDS and tok.lower() not in MATH_KEYWORDS:
                    if not (prev == "d" or tok.startswith("d") and len(tok) == 2):
                        out.append("*")
            out.append(tok)
        s = " ".join(out)

    # Normalize spacing around operators
    s = re.sub(r"\s+", " ", s).strip()
    s = re.sub(r"\(\s+", "(", s)
    s = re.sub(r"\s+\)", ")", s)
    return s


def strip_trailing_equals(expr):
    """Strip open trailing `=` or `= ?` from handwritten calculations like `12V / 4kOhm =`."""
    s = expr.strip()
    m = re.match(r"^(.+?)\s*=\s*(?:\?|\.{2,}|…|_+|)\s*$", s)
    if m and "=" not in m.group(1):
        return m.group(1).strip(), True
    return s, False


def latex_to_math(raw):
    """Convert a LaTeX / mixed OCR formula string into clean `math_engine.py` syntax."""
    s = clean_ocr_raw(raw)
    if not s:
        return ""
    s = _strip_outer_math_delimiters(s)
    s = re.sub(OCR_SLASH_COMMAND, r"\\", s)
    s = _replace_environments(s)
    s = _replace_command_2arg(s, ("frac", "dfrac", "tfrac", "cfrac"), _handle_derivative_frac)
    s = _replace_command_2arg(
        s, ("binom", "dbinom", "tbinom"), lambda a, b: f"binomial({latex_to_math(a)}, {latex_to_math(b)})"
    )
    s = _replace_sqrt(s)
    s = _unwrap_text_wrappers(s)
    s = _normalize_integrals_sums_limits(s)
    s = re.sub(r"([_^])\s+\{", r"\1{", s)
    s = _normalize_powers_and_subscripts(s)
    s = _normalize_units_and_symbols(s)
    # Remove any stray `$` or braces left over from partial LaTeX
    s = s.replace("$", " ")
    # Convert leftover `{...}` to `(...)` only if needed
    s = s.replace("{", "(").replace("}", ")")
    s = _parenthesize_bare_functions(s)
    s = _fix_implicit_mul_and_units(s)
    return s


def clean_plain_text(raw):
    """Clean OCR output for a plain text block on the canvas (preserving readable Unicode)."""
    s = clean_ocr_raw(raw)
    if not s:
        return ""
    # Replace inline `$ ... $` math snippets inside prose with readable Unicode
    def fmt_inline(m):
        inner = m.group(1).strip()
        inner = (
            inner.replace(r"\Omega", "Ω")
            .replace(r"\mu", "μ")
            .replace(r"\pi", "π")
            .replace(r"\cdot", "·")
            .replace(r"\times", "×")
            .replace(r"\to", "→")
            .replace(r"\rightarrow", "→")
            .replace(r"\Rightarrow", "⇒")
            .replace(r"\le", "≤")
            .replace(r"\ge", "≥")
            .replace(r"\neq", "≠")
            .replace(r"\approx", "≈")
            .replace(r"\pm", "±")
            .replace(r"\infty", "∞")
            .replace(r"\circ", "°")
        )
        inner = re.sub(r"\\(?:mathrm|text|mathbf|operatorname)\{([^{}]*)\}", r"\1", inner)
        inner = re.sub(r"\^\{2\}", "²", inner)
        inner = re.sub(r"\^\{3\}", "³", inner)
        inner = re.sub(r"\^\{([^{}]+)\}", r"^\1", inner)
        inner = re.sub(r"_\{([^{}]+)\}", r"_\1", inner)
        inner = re.sub(r"\\[,;! ]", " ", inner)
        return re.sub(r"\s+", " ", inner).strip()

    s = re.sub(r"\$\$([\s\S]*?)\$\$", fmt_inline, s)
    s = re.sub(r"\$([^$\n]+?)\$", fmt_inline, s)
    # Clean stray markdown heading hashes into plain heading text (preserve bullet lists `- `)
    lines = []
    for line in s.split("\n"):
        line = re.sub(r"^#{1,6}\s+", "", line.strip())
        line = re.sub(r"\*\*(.+?)\*\*", r"\1", line)
        line = re.sub(r"__(.+?)__", r"\1", line)
        if line:
            lines.append(line)
    return "\n".join(lines).strip()


def _has_non_ascii_prose_letters(s):
    """Detect Polish/European prose letters (ą, ć, ę, ł, ń, ó, ś, ź, ż, etc.) outside math keywords."""
    for ch in s:
        if ord(ch) > 127 and ch.isalpha():
            # Allow Greek letters and Ohm/micro
            name = unicodedata.name(ch, "")
            if any(k in name for k in ("GREEK", "OHM", "MICRO")):
                continue
            return True
    return False


def looks_like_math_candidate(raw_text):
    """Fast heuristic on Pass 1 (`Text Recognition:`) to decide whether to invoke Pass 2 (`Formula Recognition:`)."""
    s = clean_ocr_raw(raw_text)
    if not s:
        return False

    # Natural Polish/English math commands
    if re.match(
        r"^(?:int|integral|∫|całka|calka|lim|limit|granica|sum|Σ|suma|prod|plot|wykres|solve|rozwiąż|rozwiaz|d(?:\^?\d+)?/d[a-z]|laplace|ilaplace|det|inv|factor|expand|simplify|uprość|uprosc)\b",
        s,
        re.I,
    ):
        return True

    # Explicit LaTeX delimiters or math macros
    if TEX_MARKUP.search(s) or re.search(r"\[\s*\[", s):
        return True
    if _is_prose_with_units(s):
        return False

    # Math operators, powers, units, equations
    if re.search(r"(=|:=|\^|√|∫|∑|∏|∠|\|\||Ω|±|÷|×|²|³|⁻¹)", s):
        return True

    # Numbers with SI/electrical units or arithmetic operators between numbers/vars
    if NUMBER_WITH_UNIT.search(s):
        return True
    if re.search(r"(?:\d|\)|[A-Za-z])\s*[+*/]\s*(?:\d|\(|[A-Za-z])", s):
        return True
    if re.search(r"(?:\d|\))\s*-\s*(?:\d|\(|[A-Za-z])", s):
        return True
    if re.search(r"\b(?:sin|cos|tan|ln|log|sqrt|exp|det)\s*\(", s):
        return True
    return False


def is_unit_conversion_suffix(raw_text):
    """Detect standalone unit conversion modifier written next to a formula, e.g. `in mA` or `-> m/s`."""
    s = clean_plain_text(raw_text).strip()
    m = re.fullmatch(r"(?:in|w|->|→)\s+([A-Za-zΩµμ°0-9/*^ ]+)", s, re.I)
    if not m:
        return None
    rhs = m.group(1).replace("Ω", "ohm").replace("µ", "u").replace("μ", "u")
    toks = re.findall(r"[A-Za-z_]\w*", rhs)
    if toks and all(t in KNOWN_UNITS for t in toks):
        return s
    return None


def _is_genuine_math_expression(expr, existing_scope_names=()):
    """Guard against plain words (like `Notatki` or `Zadanie`) being parsed as bare SymPy symbols."""
    s = expr.strip()
    if not s or len(s) > 400 or "\\" in s:
        return False
    if re.match(r"^int\^|^int_[^\s^]+(?:\s|$)", s) or re.fullmatch(r"int(?:\s+d[A-Za-z])?", s):
        return False

    # Reject if it has prose diacritics outside recognized Polish math commands
    stripped_cmds = re.sub(
        r"\b(?:całka|rozwiąż|uprość|wykres|pochodna|granica|suma|iloczyn|od|do|dla|na)\b",
        "",
        s,
        flags=re.I,
    )
    if _has_non_ascii_prose_letters(stripped_cmds):
        return False

    # Check if expression contains any real mathematical structure
    has_math_signal = bool(
        re.search(
            r"(=|:=|[+\-*/^!]|∠|\|\||\[\[|\b(?:int|lim|sum|prod|plot|wykres|solve|diff|det|inv|laplace|ilaplace|sqrt|sin|cos|tan|ln|log|log10|log2|exp|abs|polar|phasor|parallel|factor|expand|simplify|grad|div|curl|taylor)\b)",
            s,
            re.I,
        )
        or re.search(
            r"\d+(?:\.\d+)?\s*(?:kOhm|MOhm|mOhm|ohm|kHz|MHz|GHz|Hz|mH|uH|uF|nF|pF|mA|uA|kA|mV|kV|mW|kW|km|cm|mm|kg|ms|us|ns|V|A|W|N|J|Pa|bar)\b",
            s,
        )
    )
    if not has_math_signal:
        return False

    # Reject pure hyphenated words or dates like `2026-12-13` or `re-check` or `e-mail`
    if re.fullmatch(r"\d{4}-\d{1,2}-\d{1,2}", s) or re.fullmatch(r"\d{1,2}[./-]\d{1,2}[./-]\d{2,4}", s):
        return False
    if re.fullmatch(r"[A-Za-z]{2,}\s*-\s*[A-Za-z]{2,}", s):
        return False

    # Check identifiers: reject if there are multiple unexplained long prose words (>3 chars)
    known = set(FUNCTIONS.keys()) | set(CONSTANTS.keys()) | set(SHORT_UNITS.keys()) | MATH_KEYWORDS | set(existing_scope_names)
    words = re.findall(r"\b[A-Za-z_][A-Za-z0-9_]*\b", s)
    unknown_long = []
    for w in words:
        if w in known or w.lower() in MATH_KEYWORDS:
            continue
        # Allow short variable names (1-2 chars), subscripted vars like `R_1`/`U_we`, or `int_0` bounds
        if (
            len(w) <= 2
            or w.lower().startswith("int_")
            or re.fullmatch(r"[A-Za-z]_[A-Za-z0-9]{1,4}", w)
            or re.fullmatch(r"[A-Za-z]\d{1,2}", w)
        ):
            continue
        unknown_long.append(w)

    # Allow at most 1 short identifier on the LHS of an assignment like `imp = 3 + 4j` or `moc = U * I`
    if len(unknown_long) >= 2:
        return False
    if len(unknown_long) == 1:
        lhs = s.split("=", 1)[0].strip() if "=" in s else ""
        if unknown_long[0] != lhs and len(unknown_long[0]) > 4:
            return False

    return True


def _extract_scope_names(existing_formulas):
    names = set()
    for f in existing_formulas or []:
        m = re.match(r"^\s*([A-Za-z_]\w*)(?:\([^)]*\))?\s*(?::=|=)(?!=)", str(f))
        if m:
            names.add(m.group(1))
    return names


def _split_formula_lines(raw_formula):
    """Split multi-line LaTeX or OCR formula into logical lines while keeping environments intact."""
    s = _strip_outer_math_delimiters(clean_ocr_raw(raw_formula))
    if not s:
        return []
    # Keep matrices, determinants, and cases intact!
    if re.search(r"\\begin\{(?:cases|array|[bpBv]?matrix|smallmatrix)\}", s):
        return [s]
    # Split on LaTeX `\\` or newlines
    parts = re.split(r"\\\\|\n", s)
    out = []
    for part in parts:
        p = part.replace("&", " ").strip()
        if p:
            out.append(p)
    return out


def _latex_transcription(text_output, formula_output, mode):
    """Keep structured formulas that can be typeset but cannot be calculated."""
    if not formula_output or (
        mode == "auto" and any(
            re.search(r"[^\W\d_]{3,}", line) and not looks_like_math_candidate(line)
            for line in text_output.splitlines()
        )
    ):
        return None
    formula = _strip_outer_math_delimiters(formula_output)
    if len(formula) > 1600 or "?" in formula or re.search(r"\{\s*\}", formula):
        return None
    matrix = re.search(
        r"\\begin\{(array|[bpBvV]?matrix|smallmatrix)\}(?:\{[clr|]+\})?"
        r"([\s\S]*?)\\end\{\1\}", formula,
    )
    if matrix:
        rows = [row.strip().split("&") for row in matrix[2].split(r"\\")]
        if not rows or not all(len(row) == len(rows[0]) and all(cell.strip() for cell in row) for row in rows):
            return None
    elif not re.search(r"\\(?:frac|int|lim|sum|prod|partial|nabla|sqrt)(?![A-Za-z])", formula):
        return None
    return {"items": [{"kind": "latex", "sourceLatex": formula}], "decision": "math"}


def _is_coupled_equation_system(exprs, scope_names):
    """Detect whether 2-4 consecutive equations form a coupled system (e.g. `2x+y=5` and `x-y=1`)."""
    if not (2 <= len(exprs) <= 4):
        return False
    if not all("=" in e and ":=" not in e for e in exprs):
        return False
    # If any line is a simple variable definition like `R = 4kOhm` or `U = 12V`, keep them separate!
    for e in exprs:
        lhs, rhs = e.split("=", 1)
        lhs = lhs.strip()
        rhs = rhs.strip()
        if re.fullmatch(r"[A-Za-z_]\w*", lhs) and lhs not in re.findall(r"\b[A-Za-z_]\w*\b", rhs):
            # Check if RHS has no unknown free variables (it's a constant/unit assignment)
            rhs_ids = set(re.findall(r"\b[A-Za-z_]\w*\b", rhs))
            unknowns = rhs_ids - set(CONSTANTS) - set(FUNCTIONS) - set(SHORT_UNITS) - scope_names
            if not unknowns:
                return False
    # Otherwise, check if the equations share at least one unknown symbol
    known = set(CONSTANTS) | set(FUNCTIONS) | set(SHORT_UNITS) | scope_names
    var_sets = []
    for e in exprs:
        ids = {t for t in re.findall(r"\b[A-Za-z_]\w*\b", e) if t not in known}
        if not ids:
            return False
        var_sets.append(ids)
    union = set().union(*var_sets)
    return len(union) >= 2 and any(len(a & b) > 0 for i, a in enumerate(var_sets) for b in var_sets[i + 1 :])


def _validate_math_batch(candidates, existing_formulas, calc_fn=calculate):
    """Validate candidate formula(s) against existing sheet formulas using SymPy."""
    prefix = list(existing_formulas or [])
    res = calc_fn(prefix + list(candidates))
    tail = res[len(prefix) :]
    if len(tail) != len(candidates):
        return None
    if any("error" in item for item in tail):
        return None
    return tail


def _try_split_mixed_line(raw_text, existing_formulas, scope_names, calc_fn=calculate):
    """Split a mixed handwritten line like `Prawo Ohma: U = I * R` or `Zad. 1: x^2 - 5x + 6 = 0`."""
    s = clean_ocr_raw(raw_text)
    if "\n" in s or ":" not in s:
        return None
    # Match `<prose label>: <math tail>`
    m = re.match(r"^([^:$=]{2,48}:)\s+(.+)$", s)
    if not m:
        return None
    label = clean_plain_text(m.group(1))
    tail_raw = m.group(2).strip()
    if not label or TEX_MARKUP.search(label) or not tail_raw or not looks_like_math_candidate(tail_raw):
        return None
    expr, _ = strip_trailing_equals(latex_to_math(tail_raw))
    if not _is_genuine_math_expression(expr, scope_names):
        return None
    validated = _validate_math_batch([expr], existing_formulas, calc_fn)
    if not validated:
        return None
    return [
        {"kind": "text", "text": label},
        {"kind": "math", "formula": expr, "computed": validated[0]},
    ]


def _has_unparsed_math(raw):
    cleaned = clean_plain_text(raw)
    return bool(
        TEX_MARKUP.search(cleaned)
        or RAW_FORMULA_SYNTAX.search(cleaned)
        or re.match(r"^(?:\d+(?:[.,]\d+)?|[A-Za-z])\s*[=+^*/]", cleaned)
    )


def _is_prose_with_units(text):
    # A number with a unit in a sentence is part of the prose. An explicit formula or
    # a label followed by one is handled by the normal math path.
    if (
        not NUMBER_WITH_UNIT.search(text)
        or TEX_MARKUP.search(text)
        or re.search(r"[:=^+*√∫∑∏±]|\d\s*(?:[A-Za-zΩµμ]+)?\s*[/×÷-]\s*\d", text)
    ):
        return False
    words = re.findall(r"(?<!\w)[^\W\d_]{3,}(?!\w)", text)
    return len(words) >= 2 and _has_non_ascii_prose_letters(" ".join(words))


def classify_and_parse(
    text_output,
    formula_output=None,
    mode="auto",
    existing_formulas=None,
    calc_fn=calculate,
):
    """Classify OCR output into structured Kartka canvas items (`math`, `text`, or mixed list).

    Returns a dict:
      {
        "items": [
          {"kind": "math", "formula": "...", "computed": {...}},
          {"kind": "text", "text": "..."},
          {"kind": "unit_suffix", "suffix": "in mA", "text": "in mA"},
        ],
        "decision": "math" | "text" | "mixed" | "unit_suffix" | "empty" | "unrecognized_math",
      }
    """
    existing_formulas = list(existing_formulas or [])
    scope_names = _extract_scope_names(existing_formulas)
    raw_text = clean_ocr_raw(text_output)
    raw_formula = clean_ocr_raw(formula_output) if formula_output else ""

    if not raw_text and not raw_formula:
        return {"items": [], "decision": "empty"}

    # Forced text-only mode
    if mode == "text":
        cleaned = clean_plain_text(raw_text or raw_formula)
        if not cleaned:
            return {"items": [], "decision": "empty"}
        if TEX_MARKUP.search(cleaned) or RAW_FORMULA_SYNTAX.search(cleaned):
            return {"items": [], "decision": "unrecognized_math"}
        return {"items": [{"kind": "text", "text": cleaned}], "decision": "text"}

    # Check standalone unit conversion modifier (e.g. `in mA`, `-> m/s`)
    if mode == "auto" and raw_text:
        suffix = is_unit_conversion_suffix(raw_text)
        if suffix:
            return {
                "items": [{"kind": "unit_suffix", "suffix": suffix, "text": suffix}],
                "decision": "unit_suffix",
            }

    # Check mixed `Label: Math` line in auto mode before treating entire block as formula
    if mode == "auto" and raw_text:
        mixed = _try_split_mixed_line(raw_text, existing_formulas, scope_names, calc_fn)
        if mixed:
            return {"items": mixed, "decision": "mixed"}
        if _is_prose_with_units(raw_text):
            return {"items": [{"kind": "text", "text": clean_plain_text(raw_text)}], "decision": "text"}

    # Try math parsing (preferring Formula Recognition output when available, falling back to Text output)
    sources_to_try = []
    if raw_formula:
        sources_to_try.append(raw_formula)
    if raw_text and raw_text != raw_formula:
        sources_to_try.append(raw_text)
    # The formula prompt can omit prose from a mixed block. Read the text layout first in that case.
    if "\n" in raw_text and any(
        re.search(r"[^\W\d_]{3,}", line) and not looks_like_math_candidate(line)
        for line in raw_text.splitlines()
    ):
        sources_to_try.sort(key=lambda src: src != raw_text)

    should_try_math = mode == "math" or any(looks_like_math_candidate(src) for src in sources_to_try)

    if should_try_math:
        for src in sources_to_try:
            raw_lines = _split_formula_lines(src)
            if not raw_lines:
                continue
            translated = []
            translated_sources = []
            for ln in raw_lines:
                expr, _ = strip_trailing_equals(latex_to_math(ln))
                if expr:
                    translated.append(expr)
                    translated_sources.append(ln)
            if not translated:
                continue

            # Combine coupled system of equations into a single SymPy solve cell
            if _is_coupled_equation_system(translated, scope_names):
                combined = ", ".join(translated)
                if _is_genuine_math_expression(combined, scope_names):
                    validated = _validate_math_batch([combined], existing_formulas, calc_fn)
                    if validated:
                        return {
                            "items": [{"kind": "math", "formula": combined, "computed": validated[0]}],
                            "decision": "math",
                        }

            # Try validating all lines together (so upstream definitions like R=4kOhm feed into U=I*R!)
            local_scope = set(scope_names)
            all_genuine = True
            for expr in translated:
                if not _is_genuine_math_expression(expr, local_scope):
                    all_genuine = False
                    break
                m_def = re.match(r"^\s*([A-Za-z_]\w*)(?:\([^)]*\))?\s*(?::=|=)(?!=)", expr)
                if m_def:
                    local_scope.add(m_def.group(1))

            if all_genuine:
                validated = _validate_math_batch(translated, existing_formulas, calc_fn)
                if validated:
                    return {
                        "items": [
                            {"kind": "math", "formula": expr, "computed": val,
                             "sourceLatex": ln if re.search(r"\\begin\{array\}\s*\{[clr]*\|", ln) else ""}
                            for expr, val, ln in zip(translated, validated, translated_sources)
                        ],
                        "decision": "math",
                    }

            # Multi-line mixed block (e.g. a prose heading line + an equation line below it!)
            if mode == "auto" and len(raw_lines) > 1:
                mixed_items = []
                acc_formulas = list(existing_formulas)
                acc_scope = set(scope_names)
                has_math = False
                has_text = False
                for orig_line in raw_lines:
                    # Try `Label: Math` on this line first
                    split_line = _try_split_mixed_line(orig_line, acc_formulas, acc_scope, calc_fn)
                    if split_line:
                        mixed_items.extend(split_line)
                        for it in split_line:
                            if it["kind"] == "math":
                                acc_formulas.append(it["formula"])
                                acc_scope |= _extract_scope_names([it["formula"]])
                        has_math = has_text = True
                        continue
                    expr, _ = strip_trailing_equals(latex_to_math(orig_line))
                    if _is_genuine_math_expression(expr, acc_scope):
                        val = _validate_math_batch([expr], acc_formulas, calc_fn)
                        if val:
                            mixed_items.append({"kind": "math", "formula": expr, "computed": val[0]})
                            acc_formulas.append(expr)
                            acc_scope |= _extract_scope_names([expr])
                            has_math = True
                            continue
                    if _has_unparsed_math(orig_line):
                        break
                    txt = clean_plain_text(orig_line)
                    if txt:
                        mixed_items.append({"kind": "text", "text": txt})
                        has_text = True
                else:
                    if has_math:
                        return {
                            "items": mixed_items,
                            "decision": "mixed" if has_text else "math",
                        }
                if src == raw_text and has_text:
                    return {"items": [], "decision": "unrecognized_math"}

    transcription = _latex_transcription(raw_text, raw_formula, mode)
    if transcription:
        return transcription
    if mode == "math" or any(_has_unparsed_math(line) for line in raw_text.splitlines()):
        return {"items": [], "decision": "unrecognized_math"}
    cleaned = clean_plain_text(raw_text or raw_formula)
    if not cleaned:
        return {"items": [], "decision": "empty"}
    return {"items": [{"kind": "text", "text": cleaned}], "decision": "text"}
