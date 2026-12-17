"""Worksheet expressions. Safe AST evaluator with WolframAlpha-style natural math syntax."""

import ast
import io
import json
import math
import operator
import re
import sys
import tokenize

import sympy as sp
from sympy.physics import units as u
from sympy.physics.units.quantities import Quantity
from sympy.physics.units.systems.si import SI

DIM_SYS = SI.get_dimension_system()
BASE_DIMS = (
    u.length,
    u.mass,
    u.time,
    u.current,
    u.temperature,
    u.amount_of_substance,
    u.luminous_intensity,
)
BASE_SYMS = {d: sp.Symbol(f"__dim_{i}__", positive=True) for i, d in enumerate(BASE_DIMS)}
BASE_SET = set(BASE_SYMS.values())


def _make_unit(name, abbrev, scale, base, latex_repr):
    q = Quantity(name, abbrev=abbrev, latex_repr=latex_repr)
    SI.set_quantity_dimension(q, SI.get_quantity_dimension(base))
    SI.set_quantity_scale_factor(q, sp.sympify(scale) * base)
    return q


MILLIOHM = _make_unit("milliohm", "mOhm", sp.Rational(1, 1000), u.ohm, r"\text{m}\Omega")
KILOOHM = _make_unit("kiloohm", "kOhm", 1000, u.ohm, r"\text{k}\Omega")
MEGAOHM = _make_unit("megaohm", "MOhm", 10**6, u.ohm, r"\text{M}\Omega")
GIGAOHM = _make_unit("gigaohm", "GOhm", 10**9, u.ohm, r"\text{G}\Omega")

MICROVOLT = _make_unit("microvolt", "uV", sp.Rational(1, 10**6), u.volt, r"\mu\text{V}")
MILLIVOLT = _make_unit("millivolt", "mV", sp.Rational(1, 1000), u.volt, r"\text{mV}")
KILOVOLT = _make_unit("kilovolt", "kV", 1000, u.volt, r"\text{kV}")

MICROAMPERE = _make_unit("microampere", "uA", sp.Rational(1, 10**6), u.ampere, r"\mu\text{A}")
MILLIAMPERE = _make_unit("milliampere", "mA", sp.Rational(1, 1000), u.ampere, r"\text{mA}")
KILOAMPERE = _make_unit("kiloampere", "kA", 1000, u.ampere, r"\text{kA}")

MILLIFARAD = _make_unit("millifarad", "mF", sp.Rational(1, 1000), u.farad, r"\text{mF}")
MICROFARAD = _make_unit("microfarad", "uF", sp.Rational(1, 10**6), u.farad, r"\mu\text{F}")
NANOFARAD = _make_unit("nanofarad", "nF", sp.Rational(1, 10**9), u.farad, r"\text{nF}")
PICOFARAD = _make_unit("picofarad", "pF", sp.Rational(1, 10**12), u.farad, r"\text{pF}")

MILLIHENRY = _make_unit("millihenry", "mH", sp.Rational(1, 1000), u.henry, r"\text{mH}")
MICROHENRY = _make_unit("microhenry", "uH", sp.Rational(1, 10**6), u.henry, r"\mu\text{H}")
NANOHENRY = _make_unit("nanohenry", "nH", sp.Rational(1, 10**9), u.henry, r"\text{nH}")

KILOHERTZ = _make_unit("kilohertz", "kHz", 1000, u.hertz, r"\text{kHz}")
MEGAHERTZ = _make_unit("megahertz", "MHz", 10**6, u.hertz, r"\text{MHz}")
GIGAHERTZ = _make_unit("gigahertz", "GHz", 10**9, u.hertz, r"\text{GHz}")

MILLIWATT = _make_unit("milliwatt", "mW", sp.Rational(1, 1000), u.watt, r"\text{mW}")
KILOWATT = _make_unit("kilowatt", "kW", 1000, u.watt, r"\text{kW}")
MEGAWATT = _make_unit("megawatt", "MW", 10**6, u.watt, r"\text{MW}")

KILOJOULE = _make_unit("kilojoule", "kJ", 1000, u.joule, r"\text{kJ}")
KILONEWTON = _make_unit("kilonewton", "kN", 1000, u.newton, r"\text{kN}")
KILOPASCAL = _make_unit("kilopascal", "kPa", 1000, u.pascal, r"\text{kPa}")
MEGAPASCAL = _make_unit("megapascal", "MPa", 10**6, u.pascal, r"\text{MPa}")
BAR = _make_unit("bar", "bar", 10**5, u.pascal, r"\text{bar}")
MILLITESLA = _make_unit("millitesla", "mT", sp.Rational(1, 1000), u.tesla, r"\text{mT}")

MICROMETER = _make_unit("micrometer", "um", sp.Rational(1, 10**6), u.meter, r"\mu\text{m}")
NANOMETER = _make_unit("nanometer", "nm", sp.Rational(1, 10**9), u.meter, r"\text{nm}")
MILLISECOND = _make_unit("millisecond", "ms", sp.Rational(1, 1000), u.second, r"\text{ms}")
MICROSECOND = _make_unit("microsecond", "us", sp.Rational(1, 10**6), u.second, r"\mu\text{s}")
NANOSECOND = _make_unit("nanosecond", "ns", sp.Rational(1, 10**9), u.second, r"\text{ns}")

ANGLE_UNITS = {u.degree, u.radian}

# Canonical target units indexed by exact SI base-symbol dimension signature for auto-simplification
PREFERRED_UNITS = [
    u.ohm,
    u.volt,
    u.ampere,
    u.watt,
    u.joule,
    u.newton,
    u.pascal,
    u.farad,
    u.henry,
    u.hertz,
    u.coulomb,
    u.tesla,
    u.weber,
    u.meter / u.second,
    u.meter / u.second**2,
    u.meter,
    u.kilogram,
    u.second,
]

# Short unit aliases recognized when attached to numbers (12V, 5A, 10m) or inside `in <unit>`
SHORT_UNITS = {
    "V": "volt",
    "A": "ampere",
    "W": "watt",
    "J": "joule",
    "N": "newton",
    "F": "farad",
    "H": "henry",
    "C": "coulomb",
    "T": "tesla",
    "Pa": "pascal",
    "Wb": "weber",
    "K": "kelvin",
    "m": "meter",
    "s": "second",
    "h": "hour",
    "g": "gram",
    "min": "minute",
}


def _quantity_to_si(q):
    scale = SI.get_quantity_scale_factor(q)
    dim = SI.get_quantity_dimension(q)
    deps = DIM_SYS.get_dimensional_dependencies(dim)
    expr = sp.sympify(scale)
    for d, power in deps.items():
        expr *= BASE_SYMS[d] ** sp.sympify(power)
    return expr


def _to_si_symbols(expr):
    qs = expr.atoms(Quantity)
    if not qs:
        return expr
    return expr.xreplace({q: _quantity_to_si(q) for q in qs})


def _strip_angles(expr):
    if not isinstance(expr, sp.Expr) or not expr.has(*ANGLE_UNITS):
        return expr
    repl = {}
    if expr.has(u.degree):
        repl[u.degree] = sp.pi / 180
    if expr.has(u.radian):
        repl[u.radian] = sp.Integer(1)
    return expr.xreplace(repl)


def _dim_sig(node):
    if node == 0:
        return None
    if node in BASE_SET:
        return {node: sp.Integer(1)}
    if not isinstance(node, sp.Expr) or not node.has(*BASE_SET):
        return {}
    if isinstance(node, sp.Mul):
        acc = {}
        for a in node.args:
            s = _dim_sig(a)
            if s is None:
                return None
            for k, v in s.items():
                acc[k] = acc.get(k, sp.Integer(0)) + v
        return {k: sp.simplify(v) for k, v in acc.items() if sp.simplify(v) != 0}
    if isinstance(node, sp.Pow):
        if node.exp.has(*BASE_SET):
            raise ValueError("Wykładnik nie może mieć jednostki")
        base_s = _dim_sig(node.base)
        if base_s is None:
            return None
        return {
            k: sp.simplify(v * node.exp)
            for k, v in base_s.items()
            if sp.simplify(v * node.exp) != 0
        }
    if isinstance(node, sp.Add):
        sigs = []
        for a in node.args:
            s = _dim_sig(a)
            if s is not None:
                sigs.append(tuple(sorted((k.name, v) for k, v in s.items())))
        if len(set(sigs)) > 1:
            raise ValueError("Niezgodne jednostki")
        if not sigs:
            return {}
        return {sp.Symbol(k, positive=True): v for k, v in sigs[0]}
    if isinstance(node, (sp.Abs, sp.re, sp.im, sp.conjugate)):
        return _dim_sig(node.args[0])
    if isinstance(node, sp.arg):
        _dim_sig(node.args[0])
        return {}
    if isinstance(node, sp.Eq):
        s0, s1 = _dim_sig(node.lhs), _dim_sig(node.rhs)
        if s0 is not None and s1 is not None and s0 != s1:
            raise ValueError("Niezgodne jednostki po stronach równania")
        return {}
    for a in node.args:
        s = _dim_sig(a)
        if s:
            raise ValueError("Funkcja wymaga argumentu bezwymiarowego")
    return {}


def _sig_key(expr):
    s = _dim_sig(_to_si_symbols(expr))
    if not s:
        return ()
    return tuple(sorted((k.name, v) for k, v in s.items()))


PREFERRED_BY_SIG = {_sig_key(unit): unit for unit in PREFERRED_UNITS}


def check_dims(value):
    if isinstance(value, sp.MatrixBase):
        for cell in value:
            check_dims(cell)
        return
    if isinstance(value, (list, tuple, set)):
        for item in value:
            check_dims(item)
        return
    if isinstance(value, sp.Expr) and value.has(Quantity):
        _dim_sig(_to_si_symbols(value))


def convert(value, target):
    if isinstance(value, sp.MatrixBase):
        return value.applyfunc(lambda cell: convert(cell, target))
    check_dims(value)
    check_dims(target)
    if target == 0:
        raise ValueError("Docelowa jednostka nie może być zerem")
    if value == 0:
        return sp.Integer(0) * target
    ratio = sp.simplify(_to_si_symbols(value) / _to_si_symbols(target))
    if isinstance(ratio, sp.Expr) and ratio.has(*BASE_SET):
        raise ValueError("Niezgodne jednostki")
    return ratio * target


def auto_simplify_units(value):
    """Automatically reduce mixed unit products/sums (like 12V/4kOhm or RLC impedance) to clean SI units."""
    if isinstance(value, sp.MatrixBase):
        return value.applyfunc(auto_simplify_units)
    if not isinstance(value, sp.Expr):
        return value
    qs = value.atoms(Quantity)
    if not qs:
        return value
    # Single simple unit with no compound cancellation needed (e.g. 47*ohm, 3*mA, 4*kOhm) -> keep as-is
    if len(qs) == 1:
        q = next(iter(qs))
        coeff, dep = sp.factor_terms(value).as_independent(q, as_Add=False)
        if dep == q and not coeff.has(Quantity):
            return value
    sig = _sig_key(value)
    if not sig:
        # Dimensionless ratio of units (e.g. 1*kOhm / 500*ohm -> 2)
        return sp.simplify(_to_si_symbols(value))
    target = PREFERRED_BY_SIG.get(sig)
    if target is None:
        return value
    converted = convert(value, target)
    # Pick milliamps for typical electronics currents (e.g. 0.003 A -> 3 mA) when exact clean decimal
    if target == u.ampere:
        ratio = sp.simplify(converted / u.ampere)
        if not ratio.free_symbols:
            try:
                mag = abs(complex(sp.N(ratio, 10)))
                if 1e-4 <= mag < 0.5:
                    return convert(value, MILLIAMPERE)
            except (TypeError, ValueError):
                pass
    return converted


def _trig_wrap(fn):
    return lambda x: fn(_strip_angles(x))


def _parallel(*args):
    if len(args) < 2:
        raise ValueError("parallel(Z1, Z2, …) wymaga co najmniej dwóch wartości")
    res = sp.Integer(1) / sum((sp.Integer(1) / a for a in args), sp.Integer(0))
    if isinstance(res, sp.Expr) and res.has(Quantity):
        return auto_simplify_units(res)
    return res


def _phasor(mag, angle_deg):
    rad = (
        _strip_angles(angle_deg)
        if isinstance(angle_deg, sp.Expr) and angle_deg.has(*ANGLE_UNITS)
        else angle_deg * sp.pi / 180
    )
    return mag * sp.exp(sp.I * rad)


class PolarValue:
    def __init__(self, expr):
        self.expr = expr
        self.mag = sp.simplify(sp.Abs(expr))
        self.angle_deg = sp.simplify(sp.arg(expr) * 180 / sp.pi)


class SolvedValue:
    """Clean display wrapper for automatic equation / system solutions."""

    def __init__(self, solutions, variables):
        self.solutions = solutions  # list of dicts {sym: expr}
        self.variables = variables


def _polar(z):
    check_dims(z)
    return PolarValue(auto_simplify_units(z))


def _grad(expr, variables):
    return sp.Matrix([sp.diff(expr, v) for v in variables])


def _div(vec, variables):
    items = list(vec)
    if len(items) != len(variables):
        raise ValueError("Liczba składowych wektora musi odpowiadać liczbie zmiennych")
    return sum(sp.diff(f, v) for f, v in zip(items, variables))


def _curl(vec, variables):
    f = list(vec)
    v = list(variables)
    if len(f) != 3 or len(v) != 3:
        raise ValueError("Rotacja wymaga 3 składowych i 3 zmiennych")
    return sp.Matrix(
        [
            sp.diff(f[2], v[1]) - sp.diff(f[1], v[2]),
            sp.diff(f[0], v[2]) - sp.diff(f[2], v[0]),
            sp.diff(f[1], v[0]) - sp.diff(f[0], v[1]),
        ]
    )


def _jacobian(funcs, variables):
    return sp.Matrix(list(funcs)).jacobian(list(variables))


def _hessian(expr, variables):
    return sp.hessian(expr, list(variables))


def _plot_curve(expr, symbol, low, high):
    points = []
    for i in range(241):
        x = low + (high - low) * i / 240
        try:
            val = expr.subs(symbol, x).evalf()
            if val.is_real is False:
                points.append(None)
                continue
            y = float(val)
            points.append([x, y] if math.isfinite(y) else None)
        except (ValueError, TypeError, OverflowError):
            points.append(None)
    return points


def plot(expr, interval=None):
    exprs = list(expr) if isinstance(expr, (list, tuple)) else [expr]
    if not exprs or len(exprs) > 6:
        raise ValueError("Wykres obsługuje od 1 do 6 funkcji")
    if interval is None:
        free = sorted(
            {s for e in exprs if isinstance(e, sp.Expr) for s in e.free_symbols - e.atoms(Quantity)},
            key=lambda s: (s.name not in ("x", "t"), s.name),
        )
        symbol = free[0] if free else sp.Symbol("x")
        low, high = -2 * math.pi, 2 * math.pi
    else:
        if not isinstance(interval, tuple) or len(interval) != 3:
            raise ValueError("Użyj plot(f, (x, początek, koniec)) lub plot f from a to b")
        symbol, lower, upper = interval
        low, high = float(sp.N(lower)), float(sp.N(upper))
    if not isinstance(symbol, sp.Symbol) or not math.isfinite(low + high) or low >= high:
        raise ValueError("Użyj plot(f, (x, początek, koniec))")
    series = []
    all_ys = []
    for item in exprs:
        pts = _plot_curve(item, symbol, low, high)
        series.append({"label": sp.sstr(item), "points": pts})
        all_ys.extend(p[1] for p in pts if p)
    if not all_ys:
        raise ValueError("Brak wartości rzeczywistych w tym przedziale")
    ymin, ymax = min(all_ys), max(all_ys)
    pad = (ymax - ymin) * 0.05 or 1.0
    out = {"points": series[0]["points"], "range": [low, high, ymin - pad, ymax + pad]}
    if len(series) > 1:
        out["series"] = series
    return out


def _as_matrix(m):
    if isinstance(m, sp.MatrixBase):
        return m
    if isinstance(m, list):
        return sp.Matrix(m)
    return m


FUNCTIONS = {
    name: getattr(sp, name)
    for name in (
        "sqrt asin acos atan atan2 sinh cosh tanh asinh acosh atanh exp log "
        "factorial binomial floor ceiling Mod gcd lcm Piecewise real_root "
        "simplify expand factor cancel apart together collect trigsimp radsimp "
        "diff integrate limit series summation product "
        "solve linsolve nonlinsolve solveset nsolve dsolve Eq "
        "Matrix diag eye zeros ones transpose det Abs arg conjugate re im N Rational "
        "laplace_transform inverse_laplace_transform fourier_transform inverse_fourier_transform"
    ).split()
}
FUNCTIONS.update(
    {
        "limit_above": lambda f, x, a: sp.limit(f, x, a, dir="+"),
        "limit_below": lambda f, x, a: sp.limit(f, x, a, dir="-"),
        "limit_both": lambda f, x, a: sp.limit(f, x, a, dir="+-"),
        "sin": _trig_wrap(sp.sin),
        "cos": _trig_wrap(sp.cos),
        "tan": _trig_wrap(sp.tan),
        "cot": _trig_wrap(sp.cot),
        "sec": _trig_wrap(sp.sec),
        "csc": _trig_wrap(sp.csc),
        "inv": lambda m: _as_matrix(m).inv(),
        "det": lambda m: sp.det(_as_matrix(m)),
        "transpose": lambda m: _as_matrix(m).T,
        "eigenvals": lambda m: _as_matrix(m).eigenvals(),
        "eigenvects": lambda m: _as_matrix(m).eigenvects(),
        "charpoly": lambda m, x=sp.Symbol("lambda"): _as_matrix(m).charpoly(x).as_expr(),
        "trace": lambda m: _as_matrix(m).trace(),
        "norm": lambda m: _as_matrix(m).norm(),
        "linear": lambda a, b: _as_matrix(a).LUsolve(_as_matrix(b)),
        "subs": lambda e, x, v: e.subs(x, v),
        "dot": lambda a, b: _as_matrix(a).dot(_as_matrix(b)),
        "cross": lambda a, b: _as_matrix(a).cross(_as_matrix(b)),
        "rank": lambda m: _as_matrix(m).rank(),
        "rref": lambda m: _as_matrix(m).rref()[0],
        "roots": lambda p, x: sp.roots(p, x),
        "taylor": lambda f, x=None, x0=0, n=6: sp.series(
            f, x if x is not None else _pick_var(f), x0, int(n)
        ),
        "to": convert,
        "abs": sp.Abs,
        "conj": sp.conjugate,
        "ln": sp.log,
        "log10": lambda x: sp.log(x, 10),
        "log2": lambda x: sp.log(x, 2),
        "dB": lambda x: 20 * sp.log(sp.Abs(x), 10),
        "dBp": lambda x: 10 * sp.log(sp.Abs(x), 10),
        "parallel": _parallel,
        "phasor": _phasor,
        "polar": _polar,
        "arg_deg": lambda z: sp.arg(z) * 180 / sp.pi * u.degree,
        "grad": _grad,
        "div": _div,
        "curl": _curl,
        "jacobian": _jacobian,
        "hessian": _hessian,
        "laplace": lambda f, t=sp.Symbol("t"), s=sp.Symbol("s"): sp.laplace_transform(
            f, t, s, noconds=True
        ),
        "ilaplace": lambda f, s=sp.Symbol("s"), t=sp.Symbol("t"): sp.inverse_laplace_transform(
            f, s, t
        ),
        "fourier": sp.fourier_transform,
        "ifourier": sp.inverse_fourier_transform,
        "plot": plot,
    }
)

CONSTANTS = {
    "pi": sp.pi,
    "e": sp.E,
    "i": sp.I,
    "j": sp.I,
    "oo": sp.oo,
    "inf": sp.oo,
    # Electrical / Circuits
    "volt": u.volt,
    "uV": MICROVOLT,
    "mV": MILLIVOLT,
    "kV": KILOVOLT,
    "ampere": u.ampere,
    "uA": MICROAMPERE,
    "mA": MILLIAMPERE,
    "kA": KILOAMPERE,
    "ohm": u.ohm,
    "mOhm": MILLIOHM,
    "kOhm": KILOOHM,
    "MOhm": MEGAOHM,
    "GOhm": GIGAOHM,
    "farad": u.farad,
    "mF": MILLIFARAD,
    "uF": MICROFARAD,
    "nF": NANOFARAD,
    "pF": PICOFARAD,
    "henry": u.henry,
    "mH": MILLIHENRY,
    "uH": MICROHENRY,
    "nH": NANOHENRY,
    "Hz": u.hertz,
    "kHz": KILOHERTZ,
    "MHz": MEGAHERTZ,
    "GHz": GIGAHERTZ,
    "watt": u.watt,
    "mW": MILLIWATT,
    "kW": KILOWATT,
    "MW": MEGAWATT,
    "coulomb": u.coulomb,
    "tesla": u.tesla,
    "mT": MILLITESLA,
    "weber": u.weber,
    # Mechanics / SI
    "meter": u.meter,
    "km": u.kilometer,
    "cm": u.centimeter,
    "mm": u.millimeter,
    "um": MICROMETER,
    "nm": NANOMETER,
    "kg": u.kilogram,
    "gram": u.gram,
    "mg": u.milligram,
    "second": u.second,
    "ms": MILLISECOND,
    "us": MICROSECOND,
    "ns": NANOSECOND,
    "minute": u.minute,
    "hour": u.hour,
    "newton": u.newton,
    "kN": KILONEWTON,
    "pascal": u.pascal,
    "kPa": KILOPASCAL,
    "MPa": MEGAPASCAL,
    "bar": BAR,
    "joule": u.joule,
    "kJ": KILOJOULE,
    "eV": u.electronvolt,
    "kelvin": u.kelvin,
    "degree": u.degree,
    "deg": u.degree,
    "rad": u.radian,
    # Physical constants
    "c0": u.speed_of_light,
    "g0": sp.Rational(980665, 100000) * u.meter / u.second**2,
    "eps0": u.vacuum_permittivity,
    "mu0": u.vacuum_permeability,
    "h_planck": u.planck,
    "hbar": u.hbar,
    "q_e": u.elementary_charge,
    "k_B": u.boltzmann_constant,
    "N_A": u.avogadro_constant,
    "G_grav": u.gravitational_constant,
}

# Constants that cannot be overwritten by variable assignment
RESERVED_CONSTANTS = {"pi", "e", "i", "j", "oo", "inf"} | {
    k for k, v in CONSTANTS.items() if isinstance(v, Quantity) or k in ("c0", "g0", "eps0", "mu0", "h_planck", "hbar", "q_e", "k_B", "N_A", "G_grav")
}

OPS = {
    ast.Add: operator.add,
    ast.Sub: operator.sub,
    ast.Mult: operator.mul,
    ast.Div: operator.truediv,
    ast.Pow: operator.pow,
    ast.MatMult: operator.mul,
}

UNIT_LATEX = {
    "ohm": r"\Omega",
    "mOhm": r"\text{m}\Omega",
    "kOhm": r"\text{k}\Omega",
    "MOhm": r"\text{M}\Omega",
    "GOhm": r"\text{G}\Omega",
    "volt": r"\text{V}",
    "uV": r"\mu\text{V}",
    "mV": r"\text{mV}",
    "kV": r"\text{kV}",
    "ampere": r"\text{A}",
    "uA": r"\mu\text{A}",
    "mA": r"\text{mA}",
    "kA": r"\text{kA}",
    "farad": r"\text{F}",
    "mF": r"\text{mF}",
    "uF": r"\mu\text{F}",
    "nF": r"\text{nF}",
    "pF": r"\text{pF}",
    "henry": r"\text{H}",
    "mH": r"\text{mH}",
    "uH": r"\mu\text{H}",
    "nH": r"\text{nH}",
    "Hz": r"\text{Hz}",
    "kHz": r"\text{kHz}",
    "MHz": r"\text{MHz}",
    "GHz": r"\text{GHz}",
    "watt": r"\text{W}",
    "mW": r"\text{mW}",
    "kW": r"\text{kW}",
    "MW": r"\text{MW}",
    "coulomb": r"\text{C}",
    "tesla": r"\text{T}",
    "mT": r"\text{mT}",
    "weber": r"\text{Wb}",
    "meter": r"\text{m}",
    "km": r"\text{km}",
    "cm": r"\text{cm}",
    "mm": r"\text{mm}",
    "um": r"\mu\text{m}",
    "nm": r"\text{nm}",
    "kg": r"\text{kg}",
    "gram": r"\text{g}",
    "mg": r"\text{mg}",
    "second": r"\text{s}",
    "ms": r"\text{ms}",
    "us": r"\mu\text{s}",
    "ns": r"\text{ns}",
    "minute": r"\text{min}",
    "hour": r"\text{h}",
    "newton": r"\text{N}",
    "kN": r"\text{kN}",
    "pascal": r"\text{Pa}",
    "kPa": r"\text{kPa}",
    "MPa": r"\text{MPa}",
    "bar": r"\text{bar}",
    "joule": r"\text{J}",
    "kJ": r"\text{kJ}",
    "eV": r"\text{eV}",
    "kelvin": r"\text{K}",
    "degree": r"^{\circ}",
    "deg": r"^{\circ}",
    "rad": r"\text{rad}",
    "c0": r"c_{0}",
    "g0": r"g_{0}",
    "eps0": r"\varepsilon_{0}",
    "mu0": r"\mu_{0}",
    "h_planck": r"h",
    "hbar": r"\hbar",
    "q_e": r"q_{e}",
    "k_B": r"k_{B}",
    "N_A": r"N_{A}",
    "G_grav": r"G",
}

GREEK_LATEX = {
    "alpha": r"\alpha",
    "beta": r"\beta",
    "gamma": r"\gamma",
    "Gamma": r"\Gamma",
    "delta": r"\delta",
    "Delta": r"\Delta",
    "epsilon": r"\varepsilon",
    "zeta": r"\zeta",
    "eta": r"\eta",
    "theta": r"\theta",
    "Theta": r"\Theta",
    "kappa": r"\kappa",
    "lambda": r"\lambda",
    "Lambda": r"\Lambda",
    "mu": r"\mu",
    "nu": r"\nu",
    "xi": r"\xi",
    "pi": r"\pi",
    "Pi": r"\Pi",
    "rho": r"\rho",
    "sigma": r"\sigma",
    "Sigma": r"\Sigma",
    "tau": r"\tau",
    "phi": r"\varphi",
    "Phi": r"\Phi",
    "chi": r"\chi",
    "psi": r"\psi",
    "Psi": r"\Psi",
    "omega": r"\omega",
    "Omega": r"\Omega",
    "oo": r"\infty",
    "inf": r"\infty",
}

FN_LATEX = {
    "sin": r"\sin",
    "cos": r"\cos",
    "tan": r"\tan",
    "cot": r"\cot",
    "sec": r"\sec",
    "csc": r"\csc",
    "asin": r"\arcsin",
    "acos": r"\arccos",
    "atan": r"\arctan",
    "sinh": r"\sinh",
    "cosh": r"\cosh",
    "tanh": r"\tanh",
    "ln": r"\ln",
    "log": r"\log",
    "log10": r"\log_{10}",
    "log2": r"\log_{2}",
    "det": r"\det",
    "arg": r"\arg",
    "re": r"\operatorname{Re}",
    "im": r"\operatorname{Im}",
    "rank": r"\operatorname{rank}",
    "trace": r"\operatorname{tr}",
    "gcd": r"\gcd",
    "lcm": r"\operatorname{lcm}",
}


def valid_name(name):
    return bool(re.fullmatch(r"[^\W\d]\w{0,47}", name)) and not name.startswith("_")


def _pick_var(expr):
    if isinstance(expr, sp.Expr):
        free = sorted(
            expr.free_symbols - expr.atoms(Quantity),
            key=lambda s: (s.name not in ("x", "t", "s"), s.name),
        )
        if free:
            return free[0]
    return sp.Symbol("x")


def _split_top_level(s, seps=(",",)):
    parts, depth, start = [], 0, 0
    for i, ch in enumerate(s):
        if ch in "([":
            depth += 1
        elif ch in ")]":
            depth = max(0, depth - 1)
        elif depth == 0 and ch in seps:
            parts.append(s[start:i].strip())
            start = i + 1
    parts.append(s[start:].strip())
    return parts


def _replace_unit_target(unit_str):
    """Expand short unit names like m/s, km/h, A, V, mA, Ω on the RHS of `in <unit>`."""
    s = unit_str.strip()
    s = (
        s.replace("kΩ", "kOhm")
        .replace("MΩ", "MOhm")
        .replace("GΩ", "GOhm")
        .replace("mΩ", "mOhm")
        .replace("Ω", "ohm")
        .replace("µ", "u")
        .replace("μ", "u")
        .replace("°", "degree")
    )
    return re.sub(
        r"\b(" + "|".join(sorted(SHORT_UNITS.keys(), key=len, reverse=True)) + r")\b",
        lambda m: SHORT_UNITS[m.group(1)],
        s,
    )


def _rewrite_unicode_and_units(s, scope):
    # Unicode symbols and Greek/SI prefixes
    s = (
        s.replace("kΩ", "kOhm")
        .replace("MΩ", "MOhm")
        .replace("GΩ", "GOhm")
        .replace("mΩ", "mOhm")
        .replace("Ω", "ohm")
        .replace("µF", "uF")
        .replace("μF", "uF")
        .replace("µH", "uH")
        .replace("μH", "uH")
        .replace("µA", "uA")
        .replace("μA", "uA")
        .replace("µV", "uV")
        .replace("μV", "uV")
        .replace("µs", "us")
        .replace("μs", "us")
        .replace("µm", "um")
        .replace("μm", "um")
        .replace("²", "^2")
        .replace("³", "^3")
        .replace("⁻¹", "^(-1)")
        .replace("×", "*")
        .replace("·", "*")
        .replace("÷", "/")
        .replace("−", "-")
        .replace("π", "pi")
        .replace("∞", "oo")
        .replace("°", "*degree")
    )
    # √(x) and √2
    s = re.sub(r"√\s*\(", "sqrt(", s)
    s = re.sub(r"√\s*([A-Za-z0-9_.]+)", r"sqrt(\1)", s)

    # Compound SI units anywhere (not defined in scope): km/h, m/s, m/s^2, rad/s
    s = re.sub(r"\bkm\s*/\s*h\b", "km/hour", s)
    s = re.sub(r"\bm\s*/\s*s\b", "meter/second", s)
    s = re.sub(r"\brad\s*/\s*s\b", "rad/second", s)

    # Number directly glued to any unit (short or full): 12V -> (12*volt), 4kOhm -> (4*kOhm), 10m -> (10*meter)
    all_unit_names = sorted(
        set(SHORT_UNITS.keys()) | {k for k, v in CONSTANTS.items() if isinstance(v, Quantity)},
        key=len,
        reverse=True,
    )
    unit_pat = "|".join(all_unit_names)
    s = re.sub(
        rf"(\d+(?:\.\d+)?)({unit_pat})\b",
        lambda m: f"({m.group(1)}*{SHORT_UNITS.get(m.group(2), m.group(2))})",
        s,
    )

    # Spaced explicit units right after a number (not shadowed by scope): 4 kOhm -> (4*kOhm), 12 V -> (12*volt)
    full_units = sorted(
        {k for k, v in CONSTANTS.items() if isinstance(v, Quantity)},
        key=len,
        reverse=True,
    )
    spaced_upper = {"V": "volt", "A": "ampere", "W": "watt", "J": "joule", "N": "newton", "Pa": "pascal", "Hz": "Hz"}
    spaced_pat = "|".join(sorted(set(full_units) | set(spaced_upper.keys()), key=len, reverse=True))
    s = re.sub(
        rf"(\d+(?:\.\d+)?)\s+({spaced_pat})\b",
        lambda m: m.group(0)
        if m.group(2) in scope
        else f"({m.group(1)}*{spaced_upper.get(m.group(2), m.group(2))})",
        s,
    )
    # Spaced `m` / `s` / `h` after a number if expression already mentions another SI unit (e.g. 10 kg * g0 * 5 m)
    has_units = bool(re.search(r"\b(kg|g0|km|cm|mm|ohm|kOhm|volt|ampere|watt|joule|newton|pascal|meter|second|hour|Hz|mH|uF|mA|mV)\b", s))
    if has_units:
        s = re.sub(
            r"(\d+(?:\.\d+)?)\s+(m|s|h)\b",
            lambda m: m.group(0)
            if m.group(2) in scope
            else f"({m.group(1)}*{SHORT_UNITS[m.group(2)]})",
            s,
        )

    # Phasor operator: 230 ∠ 30 or 230 @ 30
    s = re.sub(
        r"([0-9A-Za-z_.)]+)\s*(?:∠|@)\s*([+-]?\s*[0-9A-Za-z_.*()]+)",
        r"phasor(\1, \2)",
        s,
    )

    # Parallel operator `a || b || c` -> `parallel(a, b, c)` (respecting parens)
    if "||" in s:
        s = _rewrite_parallel(s)

    # Single absolute value bars `|expr|` -> `abs(expr)`
    if "|" in s and "||" not in s:
        s = re.sub(r"\|([^|]+)\|", r"abs(\1)", s)

    # Matrix transpose shorthand `^T` -> transpose(...)
    s = re.sub(r"(\[\[[\s\S]*?\]\]|[A-Za-z_]\w*)\s*\^\s*T\b", r"transpose(\1)", s)

    # Factorial postfix `5!` or `(n+1)!`
    s = re.sub(r"(\([^()]+\)|[A-Za-z0-9_]+)\s*!", r"factorial(\1)", s)
    return s


def _rewrite_parallel(s):
    # Split on top-level `||`, recursively inside parentheses
    parts, depth, start = [], 0, 0
    i = 0
    while i < len(s):
        ch = s[i]
        if ch in "([":
            depth += 1
        elif ch in ")]":
            depth = max(0, depth - 1)
        elif depth == 0 and s[i : i + 2] == "||":
            parts.append(s[start:i].strip())
            i += 2
            start = i
            continue
        i += 1
    parts.append(s[start:].strip())
    if len(parts) > 1:
        return "parallel(" + ", ".join(_rewrite_parallel(p) for p in parts) + ")"
    # Also rewrite inside parens
    return re.sub(r"\(([^()]*\|\|[^()]*)\)", lambda m: "(" + _rewrite_parallel(m.group(1)) + ")", s)


def _rewrite_natural_commands(raw, scope):
    """Translate intuitive WolframAlpha-style commands into canonical expressions."""
    s = raw.strip()

    # Strip optional trailing unit conversion: `<expr> in <unit>` or `<expr> -> <unit>` (outside lim)
    conv_target = None
    if not re.match(r"^(?:lim|limit|granica)\b", s, re.I):
        m_in = re.search(r"\s+(?:in|w|->|→)\s+([A-Za-zΩµμ°0-9/*^ ]+)$", s)
        if m_in:
            cand_unit = _replace_unit_target(m_in.group(1))
            # Confirm RHS only mentions unit names/operators/numbers so we don't catch random words
            tokens = re.findall(r"[A-Za-z_]\w*", cand_unit)
            if tokens and all(t in CONSTANTS for t in tokens):
                s = s[: m_in.start()].strip()
                conv_target = cand_unit

    def wrap_conv(expr_str):
        return f"to({expr_str}, {conv_target})" if conv_target else expr_str

    # 1. Derivative: `d/dx expr`, `d^2/dx^2 expr`, `d2/dx2 expr`
    m = re.match(r"^d(?:\^?(\d+))?\s*/\s*d([A-Za-z_]\w*)(?:\^?\d+)?\s+(.+)$", s)
    if m:
        order, var, body = m.group(1), m.group(2), m.group(3).strip()
        return wrap_conv(f"diff({body}, {var}, {order})" if order else f"diff({body}, {var})")

    # 2. Integral: `int_0^3 x^2 dx`, `∫_0^3 x^2 dx`, `int x^2 from 0 to 3`, `int x^2 dx`, `calka x^2 dx`
    m = re.match(
        r"^(?:int|integral|∫|całka|calka)\s*(?:_\s*([^\s^]+)\s*\^\s*([^\s]+))?\s+(.+)$",
        s,
        re.I,
    )
    if m and not s.lower().startswith("integrate("):
        lo, hi, rest = m.group(1), m.group(2), m.group(3).strip()
        if lo and hi:
            lo, hi = lo.strip("{}"), hi.strip("{}")
        m_bounds = re.search(r"\s+(?:from|od)\s+(.+?)\s+(?:to|do)\s+(.+)$", rest, re.I)
        if m_bounds:
            lo, hi = m_bounds.group(1).strip(), m_bounds.group(2).strip()
            rest = rest[: m_bounds.start()].strip()
        m_dx = re.search(r"\s*d([A-Za-z])\s*$", rest)
        var = m_dx.group(1) if m_dx else None
        if m_dx:
            rest = rest[: m_dx.start()].strip()
        var = var or _infer_var_name(rest)
        if lo is not None and hi is not None:
            return wrap_conv(f"integrate({rest}, ({var}, {lo}, {hi}))")
        return wrap_conv(f"integrate({rest}, {var})")

    # 3. Limit: `lim x->0 sin(x)/x`, `limit x->oo (1+1/x)^x`
    m = re.match(
        r"^(?:lim|limit|granica)\s*\{?\s*([A-Za-z_]\w*)\s*(?:->|→)\s*([^\s}]+)\s*\}?\s+(.+)$",
        s,
        re.I,
    )
    if m:
        return wrap_conv(f"limit({m.group(3).strip()}, {m.group(1)}, {m.group(2)})")

    # 4. Sum / Product: `sum k=1..oo 1/k^2`, `sum k=1 to oo 1/k^2`, `Σ k=1..10 k^2`
    m = re.match(
        r"^(sum|Σ|suma|prod|Π|iloczyn)\s+([A-Za-z_]\w*)\s*=\s*([^\s.]+?)\s*(?:\.\.|to|do)\s*([^\s]+)\s+(.+)$",
        s,
        re.I,
    )
    if m:
        fn = "summation" if m.group(1).lower() in ("sum", "σ", "suma") else "product"
        return wrap_conv(f"{fn}({m.group(5).strip()}, ({m.group(2)}, {m.group(3)}, {m.group(4)}))")

    # 5. Plot: `plot sin(x)`, `plot sin(x), cos(x) from -pi to pi`, `wykres x^2 od -3 do 3`
    m = re.match(r"^(?:plot|wykres)\s+(.+)$", s, re.I)
    if m and not s.lower().startswith("plot("):
        rest = m.group(1).strip()
        lo = hi = None
        m_bounds = re.search(r"\s+(?:from|od)\s+(.+?)\s+(?:to|do)\s+(.+)$", rest, re.I)
        if m_bounds:
            lo, hi = m_bounds.group(1).strip(), m_bounds.group(2).strip()
            rest = rest[: m_bounds.start()].strip()
        else:
            m_on = re.search(r"\s+(?:on|na)\s*\[\s*([^,\]]+),\s*([^\]]+)\]\s*$", rest, re.I)
            if m_on:
                lo, hi = m_on.group(1).strip(), m_on.group(2).strip()
                rest = rest[: m_on.start()].strip()
        curves = _split_top_level(rest, (",",))
        target = "[" + ", ".join(curves) + "]" if len(curves) > 1 else curves[0]
        if lo is not None and hi is not None:
            var = _infer_var_name(rest)
            return f"plot({target}, ({var}, {lo}, {hi}))"
        return f"plot({target})"

    # 6. Prefix single-argument natural commands without parens: factor, expand, simplify, diff, laplace, ilaplace, det, inv, eigenvals, polar, rref
    m = re.match(
        r"^(factor|expand|simplify|uprosc|uprość|diff|pochodna|laplace|ilaplace|det|inv|eigenvals|rref|polar|taylor)\s+(.+)$",
        s,
        re.I,
    )
    if m and not re.match(r"^[A-Za-z_]+\(", s):
        cmd, body = m.group(1).lower(), m.group(2).strip()
        if cmd in ("uprosc", "uprość"):
            cmd = "simplify"
        if cmd in ("diff", "pochodna"):
            return wrap_conv(f"diff({body}, {_infer_var_name(body)})")
        return wrap_conv(f"{cmd}({body})")

    return wrap_conv(s)


def _infer_var_name(expr_str):
    ids = re.findall(r"\b([A-Za-z])\b", expr_str)
    for pref in ("x", "t", "s", "k", "n"):
        if pref in ids:
            return pref
    for cand in ids:
        if cand not in ("e", "i", "j"):
            return cand
    return "x"


def normalize_source(source, scope=None):
    s = _rewrite_unicode_and_units(source.strip(), scope or {})
    s = s.replace("^", "**")
    try:
        tokens = list(tokenize.generate_tokens(io.StringIO(s).readline))
    except tokenize.TokenError:
        return s
    parts = []
    prev = None
    for tok in tokens:
        if tok.type in (tokenize.ENDMARKER, tokenize.NEWLINE, tokenize.NL):
            continue
        if prev is not None:
            need_mul = False
            if (prev.type == tokenize.NUMBER and tok.type == tokenize.NAME) or (
                prev.type == tokenize.NUMBER and tok.type == tokenize.OP and tok.string == "("
            ):
                need_mul = True
            elif prev.type == tokenize.OP and prev.string == ")" and (
                tok.type in (tokenize.NAME, tokenize.NUMBER)
                or (tok.type == tokenize.OP and tok.string == "(")
            ):
                need_mul = True
            if need_mul:
                parts.append("*")
        parts.append(tok.string)
        prev = tok
    return " ".join(parts)


def parse_ast(source, scope=None):
    normalized = normalize_source(source, scope)
    tree = ast.parse(normalized, mode="eval").body
    if sum(1 for _ in ast.walk(tree)) > 500:
        raise ValueError("Wyrażenie jest za długie")
    return normalized, tree


def _format_ident_latex(name):
    if name in UNIT_LATEX:
        return UNIT_LATEX[name]
    if name in GREEK_LATEX:
        return GREEK_LATEX[name]
    if "_" in name:
        head, tail = name.split("_", 1)
        head_tex = GREEK_LATEX.get(head, head if len(head) <= 2 else rf"\text{{{head}}}")
        tail_tex = GREEK_LATEX.get(tail, tail if len(tail) <= 2 else rf"\text{{{tail}}}")
        return f"{head_tex}_{{{tail_tex}}}"
    m = re.fullmatch(r"([A-Za-z])(\d+)", name)
    if m:
        return f"{m.group(1)}_{{{m.group(2)}}}"
    if len(name) > 2:
        return rf"\text{{{name}}}"
    return name


def _prec(node):
    if isinstance(node, ast.BinOp):
        if isinstance(node.op, (ast.Add, ast.Sub)):
            return 1
        if isinstance(node.op, (ast.Mult, ast.Div, ast.MatMult)):
            return 2
        if isinstance(node.op, ast.Pow):
            return 4
    if isinstance(node, ast.UnaryOp):
        return 3
    return 5


def _is_2d_list_ast(node):
    return (
        isinstance(node, ast.List)
        and len(node.elts) > 0
        and all(isinstance(r, ast.List) and len(r.elts) > 0 for r in node.elts)
        and len({len(r.elts) for r in node.elts}) == 1
    )


def _ast_to_latex(node, source):
    if isinstance(node, ast.Constant):
        if isinstance(node.value, complex):
            imag = str(node.value.imag)
            if imag.endswith(".0"):
                imag = imag[:-2]
            return "j" if imag == "1" else f"{imag}j"
        seg = ast.get_source_segment(source, node)
        return seg if seg is not None else str(node.value)
    if isinstance(node, ast.Name):
        return _format_ident_latex(node.id)
    if isinstance(node, ast.UnaryOp):
        inner = _ast_to_latex(node.operand, source)
        if _prec(node.operand) < 2:
            inner = rf"\left({inner}\right)"
        return f"-{inner}" if isinstance(node.op, ast.USub) else inner
    if isinstance(node, ast.BinOp):
        if isinstance(node.op, ast.Div):
            return rf"\frac{{{_ast_to_latex(node.left, source)}}}{{{_ast_to_latex(node.right, source)}}}"
        if isinstance(node.op, ast.Pow):
            if (
                isinstance(node.left, ast.Call)
                and isinstance(node.left.func, ast.Name)
                and node.left.func.id in FN_LATEX
                and len(node.left.args) == 1
            ):
                fn = FN_LATEX[node.left.func.id]
                arg = _ast_to_latex(node.left.args[0], source)
                exp = _ast_to_latex(node.right, source)
                return rf"{fn}^{{{exp}}}\!\left({arg}\right)"
            base = _ast_to_latex(node.left, source)
            if _prec(node.left) < 4 or isinstance(node.left, ast.UnaryOp):
                base = rf"\left({base}\right)"
            exp = _ast_to_latex(node.right, source)
            return f"{base}^{{{exp}}}"
        left = _ast_to_latex(node.left, source)
        right = _ast_to_latex(node.right, source)
        if isinstance(node.op, ast.Add):
            return f"{left} + {right}"
        if isinstance(node.op, ast.Sub):
            if isinstance(node.right, ast.BinOp) and isinstance(node.right.op, (ast.Add, ast.Sub)):
                right = rf"\left({right}\right)"
            return f"{left} - {right}"
        if isinstance(node.op, (ast.Mult, ast.MatMult)):
            if _prec(node.left) < 2:
                left = rf"\left({left}\right)"
            if _prec(node.right) < 2:
                right = rf"\left({right}\right)"
            is_num_left = isinstance(node.left, ast.Constant) or (
                isinstance(node.left, ast.UnaryOp) and isinstance(node.left.operand, ast.Constant)
            )
            if isinstance(node.right, ast.Name) and node.right.id in UNIT_LATEX:
                if node.right.id in ("degree", "deg"):
                    return f"{left}{right}"
                return rf"{left}\,{right}"
            if is_num_left and (
                isinstance(node.right, (ast.Name, ast.Call))
                or (isinstance(node.right, ast.BinOp) and isinstance(node.right.op, ast.Pow))
            ):
                if isinstance(node.right, ast.Name):
                    return rf"{left}\,{right}" if len(node.right.id) > 1 else f"{left}{right}"
                return f"{left}{right}"
            return rf"{left} \cdot {right}"
    if isinstance(node, ast.Tuple):
        return rf"\left({', '.join(_ast_to_latex(e, source) for e in node.elts)}\right)"
    if isinstance(node, ast.List):
        if _is_2d_list_ast(node):
            rows = [r" & ".join(_ast_to_latex(c, source) for c in row.elts) for row in node.elts]
            return r"\begin{bmatrix}" + r" \\ ".join(rows) + r"\end{bmatrix}"
        return rf"\left[{', '.join(_ast_to_latex(e, source) for e in node.elts)}\right]"
    if isinstance(node, ast.Call) and isinstance(node.func, ast.Name):
        fn = node.func.id
        args = node.args
        if fn == "sqrt" and len(args) == 1:
            return rf"\sqrt{{{_ast_to_latex(args[0], source)}}}"
        if fn in ("abs", "Abs") and len(args) == 1:
            return rf"\left|{_ast_to_latex(args[0], source)}\right|"
        if fn == "exp" and len(args) == 1:
            return rf"e^{{{_ast_to_latex(args[0], source)}}}"
        if fn in ("conj", "conjugate") and len(args) == 1:
            return rf"\overline{{{_ast_to_latex(args[0], source)}}}"
        if fn == "norm" and len(args) == 1:
            return rf"\left\|{_ast_to_latex(args[0], source)}\right\|"
        if fn == "factorial" and len(args) == 1:
            a = _ast_to_latex(args[0], source)
            return f"{a}!" if _prec(args[0]) >= 4 else rf"\left({a}\right)!"
        if fn == "binomial" and len(args) == 2:
            return rf"\binom{{{_ast_to_latex(args[0], source)}}}{{{_ast_to_latex(args[1], source)}}}"
        if fn == "Eq" and len(args) == 2:
            return rf"{_ast_to_latex(args[0], source)} = {_ast_to_latex(args[1], source)}"
        if fn == "inv" and len(args) == 1:
            a = _ast_to_latex(args[0], source)
            return rf"{a}^{{-1}}" if isinstance(args[0], (ast.Name, ast.Call, ast.List)) else rf"\left({a}\right)^{{-1}}"
        if fn == "transpose" and len(args) == 1:
            a = _ast_to_latex(args[0], source)
            return rf"{a}^{{T}}" if isinstance(args[0], (ast.Name, ast.Call, ast.List)) else rf"\left({a}\right)^{{T}}"
        if fn == "parallel" and len(args) >= 2:
            return r" \parallel ".join(_ast_to_latex(a, source) for a in args)
        if fn == "phasor" and len(args) == 2:
            ang_tex = _ast_to_latex(args[1], source)
            if not ang_tex.endswith(r"^{\circ}"):
                ang_tex = rf"{ang_tex}^{{\circ}}"
            return rf"{_ast_to_latex(args[0], source)}\angle {ang_tex}"
        if fn == "Matrix" and len(args) == 1 and isinstance(args[0], ast.List):
            elts = args[0].elts
            if elts and all(isinstance(r, ast.List) for r in elts):
                rows = [r" & ".join(_ast_to_latex(c, source) for c in row.elts) for row in elts]
            else:
                rows = [_ast_to_latex(c, source) for c in elts]
            return r"\begin{bmatrix}" + r" \\ ".join(rows) + r"\end{bmatrix}"
        if fn == "diff" and len(args) >= 2:
            expr_tex = _ast_to_latex(args[0], source)
            var_tex = _ast_to_latex(args[1], source)
            order = _ast_to_latex(args[2], source) if len(args) >= 3 else None
            op = rf"\frac{{d^{{{order}}}}}{{d{var_tex}^{{{order}}}}}" if order else rf"\frac{{d}}{{d{var_tex}}}"
            return rf"{op}\left({expr_tex}\right)"
        if fn == "integrate" and len(args) == 2:
            expr_tex = _ast_to_latex(args[0], source)
            if isinstance(args[1], ast.Tuple) and len(args[1].elts) == 3:
                v, lo, hi = (_ast_to_latex(e, source) for e in args[1].elts)
                return rf"\int_{{{lo}}}^{{{hi}}} {expr_tex}\,d{v}"
            return rf"\int {expr_tex}\,d{_ast_to_latex(args[1], source)}"
        if fn == "limit" and len(args) >= 3:
            return rf"\lim_{{{_ast_to_latex(args[1], source)} \to {_ast_to_latex(args[2], source)}}} {_ast_to_latex(args[0], source)}"
        if fn in ("summation", "product") and len(args) == 2 and isinstance(args[1], ast.Tuple) and len(args[1].elts) == 3:
            op = r"\sum" if fn == "summation" else r"\prod"
            v, lo, hi = (_ast_to_latex(e, source) for e in args[1].elts)
            return rf"{op}_{{{v}={lo}}}^{{{hi}}} {_ast_to_latex(args[0], source)}"
        if fn == "laplace" and len(args) >= 1:
            out_var = _ast_to_latex(args[2], source) if len(args) >= 3 else "s"
            return rf"\mathcal{{L}}\left\{{{_ast_to_latex(args[0], source)}\right\}}\!\left({out_var}\right)"
        if fn == "ilaplace" and len(args) >= 1:
            out_var = _ast_to_latex(args[2], source) if len(args) >= 3 else "t"
            return rf"\mathcal{{L}}^{{-1}}\left\{{{_ast_to_latex(args[0], source)}\right\}}\!\left({out_var}\right)"
        if fn == "to" and len(args) == 2:
            return rf"\left[{_ast_to_latex(args[0], source)}\right]_{{{_ast_to_latex(args[1], source)}}}"
        if fn == "polar" and len(args) == 1:
            return rf"\operatorname{{polar}}\!\left({_ast_to_latex(args[0], source)}\right)"
        if fn == "grad" and len(args) >= 1:
            return rf"\nabla {_ast_to_latex(args[0], source)}"
        if fn == "div" and len(args) >= 1:
            return rf"\nabla \cdot {_ast_to_latex(args[0], source)}"
        if fn == "curl" and len(args) >= 1:
            return rf"\nabla \times {_ast_to_latex(args[0], source)}"
        if fn == "plot" and len(args) >= 1:
            target = _ast_to_latex(args[0], source)
            if len(args) >= 2 and isinstance(args[1], ast.Tuple) and len(args[1].elts) == 3:
                v, lo, hi = (_ast_to_latex(e, source) for e in args[1].elts)
                return rf"{target},\quad {v} \in \left[{lo},\, {hi}\right]"
            return target
        if fn in FN_LATEX:
            return rf"{FN_LATEX[fn]}\!\left({', '.join(_ast_to_latex(a, source) for a in args)}\right)"
        name_tex = _format_ident_latex(fn) if len(fn) <= 2 else rf"\operatorname{{{fn}}}"
        return rf"{name_tex}\!\left({', '.join(_ast_to_latex(a, source) for a in args)}\right)"
    return ""


def _uses_j(source):
    return bool(re.search(r"(?<![A-Za-z0-9_])j(?![A-Za-z0-9_])|\d+j(?![A-Za-z0-9_])", source))


def expression_from_ast(tree, normalized, scope):
    def read(node):
        if isinstance(node, ast.Constant):
            if type(node.value) in (float, int):
                seg = ast.get_source_segment(normalized, node)
                return sp.Rational(seg) if seg is not None else sp.Rational(str(node.value))
            if isinstance(node.value, complex):
                return sp.Rational(str(node.value.imag)) * sp.I
        if isinstance(node, ast.Name) and valid_name(node.id):
            if node.id in scope:
                val = scope[node.id]
                if val is None:
                    raise ValueError(f"Popraw definicję {node.id}")
                if isinstance(val, tuple) and val[0] == "fn":
                    raise ValueError(f"Użyj {node.id}({', '.join(val[1])})")
                return val
            return CONSTANTS.get(node.id, sp.Symbol(node.id))
        if isinstance(node, ast.Tuple):
            return tuple(read(i) for i in node.elts)
        if isinstance(node, ast.List):
            values = [read(i) for i in node.elts]
            if (
                values
                and all(isinstance(r, list) and len(r) > 0 for r in values)
                and len({len(r) for r in values}) == 1
            ):
                return sp.Matrix(values)
            return values
        if isinstance(node, ast.UnaryOp) and isinstance(node.op, (ast.USub, ast.UAdd)):
            value = read(node.operand)
            return -value if isinstance(node.op, ast.USub) else value
        if isinstance(node, ast.BinOp) and type(node.op) in OPS:
            a, b = read(node.left), read(node.right)
            if isinstance(a, (list, tuple)) or isinstance(b, (list, tuple)):
                raise ValueError("Do działań na macierzach użyj [[a, b], [c, d]]")
            if isinstance(node.op, ast.Pow) and getattr(b, "is_Integer", False) and abs(b) > 10000:
                raise ValueError("Za duży wykładnik")
            if isinstance(node.op, ast.Pow) and isinstance(a, sp.MatrixBase) and b == -1:
                return a.inv()
            return OPS[type(node.op)](a, b)
        if isinstance(node, ast.Compare) and len(node.ops) == 1:
            compare = {
                ast.NotEq: sp.Ne, ast.Lt: sp.Lt, ast.LtE: sp.Le, ast.Gt: sp.Gt, ast.GtE: sp.Ge,
            }.get(type(node.ops[0]))
            if compare:
                return compare(read(node.left), read(node.comparators[0]))
        if isinstance(node, ast.Call) and isinstance(node.func, ast.Name) and not node.keywords:
            name = node.func.id
            if name in scope and isinstance(scope[name], tuple) and scope[name][0] == "fn":
                _, params, fn_ast, fn_norm, captured = scope[name]
                if len(node.args) != len(params):
                    raise ValueError(f"Funkcja {name} wymaga {len(params)} arg.")
                child = dict(captured)
                child.update(zip(params, [read(arg) for arg in node.args]))
                return expression_from_ast(fn_ast, fn_norm, child)
            if name in FUNCTIONS:
                return FUNCTIONS[name](*[read(arg) for arg in node.args])
            if valid_name(name) and len(node.args) == 1 and len(name) == 1:
                return sp.Function(name)(read(node.args[0]))
        raise ValueError("Nieznana składnia lub funkcja")

    return read(tree)


def expression(source, scope):
    normalized, tree = parse_ast(source, scope)
    return expression_from_ast(tree, normalized, scope), tree, normalized


def _fmt_float(x, sig=5):
    if abs(x) < 1e-12:
        return "0"
    if abs(x - round(x)) < 1e-9 and abs(x) < 1e9:
        return str(int(round(x)))
    return f"{x:.{sig}g}"


def _numeric_approx(value, imag_unit):
    if not isinstance(value, sp.Expr) or isinstance(value, sp.Integer):
        return None, None
    qs = value.atoms(Quantity)
    free = value.free_symbols - qs
    if free:
        return None, None
    unit_part = sp.Integer(1)
    coeff = value
    if qs:
        factored = sp.factor_terms(value)
        coeff, dep = factored.as_independent(*qs, as_Add=False)
        if dep.has(sp.Add):
            return None, None
        unit_part = dep
    try:
        ev = complex(sp.N(coeff, 12))
    except (TypeError, ValueError):
        return None, None
    re_v, im_v = ev.real, ev.imag
    if not (math.isfinite(re_v) and math.isfinite(im_v)):
        return None, None
    unit_tex = "" if unit_part == 1 else r"\," + _to_latex_value(unit_part, imag_unit)
    polar_tex = None
    if abs(im_v) > 1e-10:
        mag = math.hypot(re_v, im_v)
        ang = math.degrees(math.atan2(im_v, re_v))
        polar_tex = rf"{_fmt_float(mag)}{unit_tex}\,\angle\,{_fmt_float(ang)}^{{\circ}}"
    if isinstance(coeff, (sp.Integer, sp.Float)):
        return None, polar_tex
    if coeff.is_Add and all(
        isinstance(a, (sp.Integer, sp.Float))
        or a == sp.I
        or (
            a.is_Mul
            and len(a.args) == 2
            and sp.I in a.args
            and any(isinstance(t, (sp.Integer, sp.Float)) for t in a.args)
        )
        for a in coeff.args
    ):
        return None, polar_tex
    if abs(im_v) <= 1e-10:
        approx_tex = f"{_fmt_float(re_v)}{unit_tex}"
    elif abs(re_v) <= 1e-10:
        approx_tex = f"{_fmt_float(im_v)}{imag_unit}{unit_tex}"
    else:
        sign = "+" if im_v >= 0 else "-"
        inner = f"{_fmt_float(re_v)} {sign} {_fmt_float(abs(im_v))}{imag_unit}"
        approx_tex = rf"\left({inner}\right){unit_tex}" if unit_tex else inner
    return approx_tex, polar_tex


def _parse_fn_def(lhs):
    m = re.fullmatch(r"([^\W\d]\w{0,47})\s*\(([^)]+)\)", lhs)
    if not m:
        return None
    fn_name = m.group(1)
    params = [p.strip() for p in m.group(2).split(",")]
    if not valid_name(fn_name) or fn_name in FUNCTIONS or fn_name in RESERVED_CONSTANTS:
        return None
    if (
        not params
        or len(params) > 8
        or any(not valid_name(p) or p in RESERVED_CONSTANTS or p in FUNCTIONS for p in params)
        or len(set(params)) != len(params)
    ):
        return None
    return fn_name, params


def _to_latex_value(value, imag_unit):
    tex = sp.latex(value, imaginary_unit=imag_unit, mat_delim="[")
    return re.sub(r"(\d)\s*(\\(?:text|mu|Omega))", r"\1\\,\2", tex)


def _find_top_level_eq(s):
    """Find top-level single `=` (ignoring `:=`, `==`, `<=`, `>=`, `!=`)."""
    depth = 0
    for i, ch in enumerate(s):
        if ch in "([":
            depth += 1
        elif ch in ")]":
            depth = max(0, depth - 1)
        elif depth == 0 and ch == "=":
            prev = s[i - 1] if i > 0 else ""
            nxt = s[i + 1] if i + 1 < len(s) else ""
            if prev not in (":", "=", "<", ">", "!") and nxt != "=":
                return i
    return -1


def _solve_ode_natural(line, scope, imag_unit):
    """Solve natural ODEs like `y' = -2y`, `y'(t) = -2*y(t)`, `y'' + y = 0`."""
    m_fn = re.search(r"\b([A-Za-z])('{1,3})(?:\(([A-Za-z])\))?", line)
    if not m_fn:
        return None
    fn_name = m_fn.group(1)
    indep = m_fn.group(3) or ("x" if re.search(r"\bx\b", line) and not re.search(r"\bt\b", line) else "t")
    eq_idx = _find_top_level_eq(line)
    if eq_idx == -1:
        return None
    lhs_raw, rhs_raw = line[:eq_idx].strip(), line[eq_idx + 1 :].strip()

    def sub_ode(part):
        p = re.sub(
            rf"\b{fn_name}'''(?:\({indep}\))?",
            f"diff({fn_name}({indep}), {indep}, 3)",
            part,
        )
        p = re.sub(
            rf"\b{fn_name}''(?:\({indep}\))?",
            f"diff({fn_name}({indep}), {indep}, 2)",
            p,
        )
        p = re.sub(
            rf"\b{fn_name}'(?:\({indep}\))?",
            f"diff({fn_name}({indep}), {indep})",
            p,
        )
        # Replace standalone fn_name (including after a digit like -2y, not followed by '(') with fn_name(indep)
        p = re.sub(rf"(?<![A-Za-z_]){fn_name}\b(?!\s*\()", f"{fn_name}({indep})", p)
        return p

    lhs_val, lhs_ast, lhs_norm = expression(sub_ode(lhs_raw), scope)
    rhs_val, rhs_ast, rhs_norm = expression(sub_ode(rhs_raw), scope)
    sol = sp.dsolve(sp.Eq(lhs_val, rhs_val), sp.Function(fn_name)(sp.Symbol(indep)))
    input_tex = f"{_ast_to_latex(lhs_ast, lhs_norm)} = {_ast_to_latex(rhs_ast, rhs_norm)}"
    return {
        "value": sp.sstr(sol),
        "latex": _to_latex_value(sol, imag_unit),
        "inputLatex": input_tex,
    }


def _solve_equations(eq_parts, target_vars, scope, imag_unit):
    """Solve one or more `lhs = rhs` equations naturally, respecting units and worksheet scope."""
    exprs = []
    input_parts = []
    for part in eq_parts:
        idx = _find_top_level_eq(part)
        if idx != -1:
            l_val, l_ast, l_norm = expression(part[:idx].strip(), scope)
            r_val, r_ast, r_norm = expression(part[idx + 1 :].strip(), scope)
            exprs.append(l_val - r_val)
            input_parts.append(f"{_ast_to_latex(l_ast, l_norm)} = {_ast_to_latex(r_ast, r_norm)}")
        else:
            val, t_ast, t_norm = expression(part, scope)
            exprs.append(val)
            input_parts.append(_ast_to_latex(t_ast, t_norm))

    if target_vars:
        unknowns = [sp.Symbol(v) for v in target_vars]
    else:
        found = set()
        for e in exprs:
            if isinstance(e, sp.Expr):
                found |= e.free_symbols - e.atoms(Quantity)
        unknowns = sorted(found, key=lambda s: (s.name not in ("x", "y", "z", "t", "I", "U", "R"), s.name))
        if len(exprs) == 1 and len(unknowns) > 1:
            # Prefer solving for x/t/first single unknown if equation has parameters
            unknowns = [unknowns[0]]

    if not unknowns:
        # Pure truth check, e.g. 2 + 2 = 4
        ok = all(sp.simplify(_to_si_symbols(e)) == 0 for e in exprs)
        return {
            "value": "True" if ok else "False",
            "latex": r"\text{prawda}" if ok else r"\text{fałsz}",
            "inputLatex": r",\quad ".join(input_parts),
        }

    # Solve in SI symbols if units are present, then restore clean SI units!
    has_units = any(isinstance(e, sp.Expr) and e.has(Quantity) for e in exprs)
    sols = sp.solve(exprs, unknowns, dict=True)
    if not sols:
        raise ValueError("Brak rozwiązania symbolicznego")

    cleaned = []
    for sol in sols[:8]:
        row = {}
        for var in unknowns:
            if var in sol:
                val = auto_simplify_units(sol[var]) if has_units else sp.simplify(sol[var])
                row[var] = val
        if row:
            cleaned.append(row)

    input_tex = r",\quad ".join(input_parts)
    if len(unknowns) == 1:
        var = unknowns[0]
        vals = [row[var] for row in cleaned if var in row]
        var_tex = _format_ident_latex(var.name)
        val_tex = r",\;\; ".join(_to_latex_value(v, imag_unit) for v in vals)
        out_tex = rf"{var_tex} = {val_tex}"
        out_val = ", ".join(sp.sstr(v) for v in vals)
        approx_tex = polar_tex = None
        if len(vals) == 1:
            approx_tex, polar_tex = _numeric_approx(vals[0], imag_unit)
        entry = {"value": out_val, "latex": out_tex, "inputLatex": input_tex}
        if approx_tex:
            entry["approxLatex"] = approx_tex
        if polar_tex:
            entry["polarLatex"] = polar_tex
        return entry

    # Multiple variables
    sol_strs = []
    sol_texs = []
    for row in cleaned:
        pairs_tex = [rf"{_format_ident_latex(v.name)} = {_to_latex_value(row[v], imag_unit)}" for v in unknowns if v in row]
        pairs_str = [f"{v.name}={sp.sstr(row[v])}" for v in unknowns if v in row]
        sol_texs.append(r",\;\; ".join(pairs_tex))
        sol_strs.append("{" + ", ".join(pairs_str) + "}")
    return {
        "value": "; ".join(sol_strs),
        "latex": r"\quad\text{lub}\quad ".join(sol_texs),
        "inputLatex": input_tex,
    }


def _extract_identifiers(expr_str):
    return set(re.findall(r"\b([A-Za-z_]\w*)\b", expr_str))


def _calculate_wolfram(entry, scope, worksheet_uses_j):
    fallback = entry.get("fallback")
    if not isinstance(fallback, str) or len(fallback) > 2048:
        return None
    retry_scope = dict(scope)
    result = calculate([fallback], retry_scope, worksheet_uses_j)[0]
    if "error" in result:
        return None
    scope.update(retry_scope)
    if isinstance(entry.get("latex"), str):
        result["inputLatex"] = entry["latex"]
    return result


def calculate(lines, scope=None, worksheet_uses_j=None):
    if len(lines) > 500:
        raise ValueError("Maksymalnie 500 pól obliczeń")
    scope = {} if scope is None else scope
    results = []
    entries = [line if isinstance(line, dict) else {"source": line} for line in lines]
    if worksheet_uses_j is None:
        worksheet_uses_j = any(isinstance(e.get("source"), str) and _uses_j(e["source"]) for e in entries)
    for entry in entries:
        raw_line = entry.get("source")
        name = None
        try:
            if not isinstance(raw_line, str) or len(raw_line) > 2048:
                raise ValueError("Za długie wyrażenie")
            line = raw_line.strip()
            prefer = bool(entry.get("prefer") and line not in scope)
            if prefer:
                rendered = _calculate_wolfram(entry, scope, worksheet_uses_j)
                if rendered is not None:
                    results.append(rendered)
                    continue
            imag_unit = "j" if (_uses_j(line) or worksheet_uses_j) else "i"

            # 0. Natural `solve ...` / `rozwiąż ...` prefix without parens
            m_solve = re.match(r"^(?:solve|rozwiąż|rozwiaz)\s+(.+)$", line, re.I)
            if m_solve and not line.lower().startswith("solve("):
                rest = m_solve.group(1).strip()
                target_vars = None
                m_for = re.search(r"\s+(?:for|dla)\s+([A-Za-z_,\s]+)$", rest, re.I)
                if m_for:
                    target_vars = [v.strip() for v in m_for.group(1).split(",") if v.strip()]
                    rest = rest[: m_for.start()].strip()
                parts = _split_top_level(rest, (",", ";"))
                results.append(_solve_equations(parts, target_vars, scope, imag_unit))
                continue

            # 1. Explicit `:=` assignment (always defines variable or function)
            assignment, sep, body = line.partition(":=")
            if sep:
                lhs = assignment.strip()
                fn_def = _parse_fn_def(lhs)
                if fn_def:
                    name, params = fn_def
                    rewritten_body = _rewrite_natural_commands(body, scope)
                    fn_norm, fn_ast = parse_ast(rewritten_body, scope)
                    test_scope = dict(scope)
                    for p in params:
                        test_scope[p] = sp.Symbol(p)
                    sym_val = expression_from_ast(fn_ast, fn_norm, test_scope)
                    check_dims(sym_val)
                    scope[name] = ("fn", params, fn_ast, fn_norm, dict(scope))
                    params_tex = ", ".join(_format_ident_latex(p) for p in params)
                    input_tex = rf"{_format_ident_latex(name)}({params_tex}) := {_ast_to_latex(fn_ast, fn_norm)}"
                    results.append(
                        {
                            "value": sp.sstr(sym_val),
                            "latex": _to_latex_value(sym_val, imag_unit),
                            "inputLatex": input_tex,
                            "isDefinition": True,
                        }
                    )
                    continue
                name = lhs
                if not valid_name(name) or name in FUNCTIONS or name in RESERVED_CONSTANTS:
                    raise ValueError("Wybierz inną nazwę zmiennej")
                expr_src = _rewrite_natural_commands(body, scope)
                explicit_to = bool(re.search(r"\bto\s*\(", expr_src))
                value, tree, normalized = expression(expr_src, scope)
                check_dims(value)
                if not explicit_to:
                    value = auto_simplify_units(value)
                rhs_tex = _ast_to_latex(tree, normalized)
                input_tex = rf"{_format_ident_latex(name)} := {rhs_tex}"
                results.append(_finalize_value(value, input_tex, rhs_tex, imag_unit, name, True, scope))
                continue

            # 2. Natural ODE with prime notation (`y' = -2y`, `y'' + y = 0`)
            if "'" in line and _find_top_level_eq(line) != -1:
                ode_res = _solve_ode_natural(line, scope, imag_unit)
                if ode_res is not None:
                    results.append(ode_res)
                    continue

            # 3. System of equations separated by `,` or `;` where parts contain `=`
            top_parts = _split_top_level(line, (",", ";"))
            if len(top_parts) > 1 and all(_find_top_level_eq(p) != -1 for p in top_parts):
                results.append(_solve_equations(top_parts, None, scope, imag_unit))
                continue

            # 4. Smart single `=`: variable/function assignment OR automatic equation solving!
            # (Skip if `sum k=1..oo ...` or `lim ...`)
            eq_idx = _find_top_level_eq(line)
            if eq_idx != -1 and not re.match(r"^(?:sum|Σ|suma|prod|Π|iloczyn|lim|limit|granica)\b", line, re.I):
                lhs = line[:eq_idx].strip()
                rhs = line[eq_idx + 1 :].strip()
                fn_def = _parse_fn_def(lhs)
                if fn_def and fn_def[0] not in _extract_identifiers(rhs):
                    name, params = fn_def
                    rewritten_body = _rewrite_natural_commands(rhs, scope)
                    fn_norm, fn_ast = parse_ast(rewritten_body, scope)
                    test_scope = dict(scope)
                    for p in params:
                        test_scope[p] = sp.Symbol(p)
                    sym_val = expression_from_ast(fn_ast, fn_norm, test_scope)
                    check_dims(sym_val)
                    scope[name] = ("fn", params, fn_ast, fn_norm, dict(scope))
                    params_tex = ", ".join(_format_ident_latex(p) for p in params)
                    input_tex = rf"{_format_ident_latex(name)}({params_tex}) = {_ast_to_latex(fn_ast, fn_norm)}"
                    results.append(
                        {
                            "value": sp.sstr(sym_val),
                            "latex": _to_latex_value(sym_val, imag_unit),
                            "inputLatex": input_tex,
                            "isDefinition": True,
                        }
                    )
                    continue

                if valid_name(lhs) and lhs not in FUNCTIONS and lhs not in RESERVED_CONSTANTS:
                    rhs_rewritten = _rewrite_natural_commands(rhs, scope)
                    rhs_ids = _extract_identifiers(rhs_rewritten)
                    # If lhs is already known in scope AND rhs introduces an unknown -> solve the equation (e.g. U = I * R)!
                    rhs_unknowns = [
                        tok
                        for tok in rhs_ids
                        if tok not in scope
                        and tok not in CONSTANTS
                        and tok not in FUNCTIONS
                        and tok not in SHORT_UNITS
                    ]
                    if lhs in scope and rhs_unknowns:
                        results.append(_solve_equations([line], None, scope, imag_unit))
                        continue
                    if lhs not in rhs_ids:
                        name = lhs
                        explicit_to = bool(re.search(r"\bto\s*\(", rhs_rewritten))
                        value, tree, normalized = expression(rhs_rewritten, scope)
                        check_dims(value)
                        if not explicit_to:
                            value = auto_simplify_units(value)
                        rhs_tex = _ast_to_latex(tree, normalized)
                        input_tex = rf"{_format_ident_latex(name)} = {rhs_tex}"
                        results.append(
                            _finalize_value(value, input_tex, rhs_tex, imag_unit, name, True, scope)
                        )
                        continue

                # Otherwise it's a mathematical equation like `x^2 - 4 = 0` or `2x + 5 = 17` -> solve it!
                results.append(_solve_equations([line], None, scope, imag_unit))
                continue

            # 5. Normal expression or WolframAlpha natural command
            expr_src = _rewrite_natural_commands(line, scope)
            explicit_to = bool(re.search(r"\bto\s*\(", expr_src))
            value, tree, normalized = expression(expr_src, scope)
            check_dims(value)
            if not explicit_to:
                value = auto_simplify_units(value)
            rhs_tex = _ast_to_latex(tree, normalized)
            results.append(_finalize_value(value, rhs_tex, rhs_tex, imag_unit, None, False, scope))
        except Exception as error:
            if not entry.get("prefer"):
                rendered = _calculate_wolfram(entry, scope, worksheet_uses_j)
                if rendered is not None:
                    results.append(rendered)
                    continue
            results.append({"error": str(error)[:250]})
            if (
                name
                and valid_name(name)
                and name not in RESERVED_CONSTANTS
                and name not in FUNCTIONS
            ):
                scope[name] = None
    return results


def _finalize_value(value, input_tex, rhs_tex, imag_unit, name, is_assign, scope):
    if isinstance(value, dict) and "points" in value:
        if is_assign:
            raise ValueError("Wykres wstaw jako osobne obliczenie")
        return {"plot": value, "inputLatex": input_tex}

    if isinstance(value, PolarValue):
        _, polar_tex = _numeric_approx(value.expr, imag_unit)
        if not polar_tex:
            polar_tex = rf"{_to_latex_value(value.mag, imag_unit)}\,\angle\,{_to_latex_value(value.angle_deg, imag_unit)}^{{\circ}}"
        val_str = f"polar({sp.sstr(value.mag)}, {sp.sstr(value.angle_deg)})"
        if is_assign and name:
            scope[name] = value.expr
        return {"value": val_str, "latex": polar_tex, "inputLatex": input_tex}

    result = str(value) if isinstance(value, sp.MatrixBase) else sp.sstr(value)
    if len(result) > 6000:
        raise ValueError("Wynik jest za długi. Użyj N(…) lub simplify(…)")
    if is_assign and name:
        scope[name] = value
    val_latex = _to_latex_value(value, imag_unit)
    approx_tex, polar_tex = _numeric_approx(value, imag_unit)
    is_simple_def = bool(
        is_assign
        and not approx_tex
        and not polar_tex
        and (
            rhs_tex.replace(" ", "").replace(r"\,", "")
            == val_latex.replace(" ", "").replace(r"\,", "")
        )
    )
    entry = {"value": result, "latex": val_latex, "inputLatex": input_tex}
    if is_simple_def:
        entry["isDefinition"] = True
    if approx_tex:
        entry["approxLatex"] = approx_tex
    if polar_tex:
        entry["polarLatex"] = polar_tex
    return entry


def calculate_scoped(groups):
    return [calculate(group) for group in groups]


def main():
    if sys.platform.startswith("linux"):
        import resource

        resource.setrlimit(resource.RLIMIT_CPU, (14, 15))
        resource.setrlimit(resource.RLIMIT_AS, (768 << 20, 768 << 20))
    payload = json.load(sys.stdin)
    if isinstance(payload, dict) and isinstance(payload.get("scopes"), list):
        print(json.dumps(calculate_scoped(payload["scopes"]), ensure_ascii=True))
    else:
        print(json.dumps(calculate(payload), ensure_ascii=True))


if __name__ == "__main__":
    main()
