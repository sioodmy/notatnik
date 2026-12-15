"""Render structured matrix and calculus examples and score LaTeX transcriptions."""
from dataclasses import dataclass
import hashlib
import re

from matplotlib.font_manager import FontProperties
from matplotlib.mathtext import MathTextParser
import numpy as np
from PIL import Image, ImageDraw, ImageFont

FORMULA_TASK = "Formula Recognition:"
MATRIX_KINDS = ("matrix", "determinant", "augmented")
FORMULA_KINDS = (*MATRIX_KINDS, "calculus")
PARSER = MathTextParser("agg")

CALCULUS = (
    r"\lim_{x\to 0}\frac{\sin(@kx)}{x}",
    r"\lim_{n\to\infty}\left(1+\frac{@k}{n}\right)^n",
    r"\lim_{x\to @a}\frac{x^2-@a^2}{x-@a}",
    r"\int_0^{@a} (x^2+@kx)\,\mathrm{d}x",
    r"\int_{-@a}^{@a}\frac{1}{1+x^2}\,\mathrm{d}x",
    r"\int\frac{x}{\sqrt{x^2+@k}}\,\mathrm{d}x",
    r"\frac{\mathrm{d}}{\mathrm{d}x}\left(x^{@k}\ln x\right)",
    r"\frac{\partial f}{\partial x}(@a,@b)=@k",
    r"\nabla f(x,y)=\left(@kx+@ay,@ax+@by\right)",
    r"\sum_{n=@a}^{\infty}\frac{1}{n^{@k}}",
    r"\sum_{j=0}^{@b} \left(\frac{x}{@a}\right)^j",
    r"f(x)=\sum_{j=0}^{@k}\frac{f^{(j)}(0)}{j!}x^j",
    r"y''+@ay'+@by=\mathrm{e}^{-@kx}",
    r"\int_0^{@a}\int_0^{@b} (x+@ky)\,\mathrm{d}y\,\mathrm{d}x",
)

MATRIX_RE = re.compile(
    r"\\begin\{(bmatrix|pmatrix|Bmatrix|vmatrix|Vmatrix|matrix|smallmatrix|array)\}"
    r"(?:\{([clr|]+)\})?(.*?)\\end\{\1\}",
    re.DOTALL,
)
DISPLAY_COMMANDS = re.compile(r"\\(?:left|right|displaystyle|big[lrm]?|Big[lrm]?)(?![A-Za-z])")


@dataclass(frozen=True)
class Formula:
    latex: str
    kind: str
    cells: tuple = ()
    prefix: str = ""
    environment: str = ""


def matrix(kind, rng):
    n = rng.choice((2, 2, 3, 3, 4))
    m = n if kind == "determinant" else rng.choice((2, 3, 3, 4))
    if kind == "augmented":
        m += 1
    prefix = rng.choice(("", "A=", "B=", r"A^T=", r"A^{-1}=")) if kind == "matrix" else ""
    environment = {
        "matrix": rng.choice(("bmatrix", "bmatrix", "pmatrix")),
        "determinant": "vmatrix",
        "augmented": "array",
    }[kind]

    def entry():
        value = rng.randint(-12, 14)
        choice = rng.random()
        if choice < 0.1:
            return rng.choice(("x", "y", "a", r"\lambda", r"x_1", r"a_{23}"))
        if choice < 0.25:
            return rng.choice((
                rf"\frac{{{value}}}{{{rng.randint(2, 9)}}}",
                rf"{value}{{,}}{rng.randint(1, 9)}",
                "0",
            ))
        return str(value)

    cells = tuple(tuple(entry() for _ in range(m)) for _ in range(n))
    body = r" \\ ".join(" & ".join(row) for row in cells)
    latex = rf"\begin{{{environment}}}{body}\end{{{environment}}}"
    if kind == "augmented":
        layout = "c" * (m - 1) + "|c"
        latex = rf"\left[\begin{{array}}{{{layout}}}{body}\end{{array}}\right]"
    return Formula(prefix + latex, kind, cells, prefix, environment)


def example(kind, rng, heldout=False):
    while True:
        if kind == "calculus":
            latex = rng.choice(CALCULUS)
            for tag in ("@a", "@b", "@k"):
                latex = latex.replace(tag, str(rng.randint(2, 12)))
            formula = Formula(latex, kind)
        else:
            formula = matrix(kind, rng)
        bucket = hashlib.sha256(formula.latex.encode()).digest()[0]
        if (bucket < 36) == heldout:
            return formula


def text_mask(latex, size, family):
    parsed = PARSER.parse("$" + latex + "$", dpi=96,
                          prop=FontProperties(size=size, math_fontfamily=family))
    image = Image.fromarray(np.asarray(parsed.image))
    return image.crop(image.getbbox())


def cell_mask(value, size, family, handwriting_font):
    if handwriting_font and re.fullmatch(r"-?\d+|[axy]", value):
        font = ImageFont.truetype(str(handwriting_font), int(size * 1.65))
        probe = ImageDraw.Draw(Image.new("L", (1, 1)))
        x0, y0, x1, y1 = probe.textbbox((0, 0), value, font=font)
        mask = Image.new("L", (x1 - x0, y1 - y0))
        ImageDraw.Draw(mask).text((-x0, -y0), value, font=font, fill=255)
        return mask
    return text_mask(value, size, family)


def brackets(draw, x, y, height, environment, ink_width):
    if environment == "vmatrix":
        draw.line((x, y, x, y + height), fill=255, width=ink_width)
    elif environment == "pmatrix":
        draw.arc((x, y, x + 24, y + height), 90, 270, fill=255, width=ink_width)
    else:
        draw.line((x + 9, y, x, y, x, y + height, x + 9, y + height),
                  fill=255, width=ink_width)


def matrix_mask(formula, rng, size, family, handwriting_font):
    masks = [[cell_mask(value, size, family, handwriting_font) for value in row] for row in formula.cells]
    gap_x, gap_y = rng.randint(12, 24), rng.randint(9, 15)
    widths = [max(cell.width for cell in column) + gap_x for column in zip(*masks)]
    heights = [max(cell.height for cell in row) + gap_y for row in masks]
    prefix = text_mask(formula.prefix, size, family) if formula.prefix else None
    left = (prefix.width + 12) if prefix else 0
    width, height = sum(widths) + 32, sum(heights) + 8
    mask = Image.new("L", (left + width, height))
    y = 4
    for row, row_height in zip(masks, heights):
        x = left + 16
        for cell, column_width in zip(row, widths):
            jitter = rng.randint(-2, 2) if handwriting_font else 0
            offset = (x + (column_width - cell.width) // 2, y + (row_height - cell.height) // 2 + jitter)
            mask.paste(cell, offset)
            x += column_width
        y += row_height
    # Draw both delimiters on a separate mask so the right one is an exact mirror.
    left_bracket = Image.new("L", (14, height))
    line_width = rng.choice((2, 2, 3))
    brackets(ImageDraw.Draw(left_bracket), 2, 2, height - 5, formula.environment, line_width)
    mask.paste(left_bracket, (left, 0))
    mask.paste(left_bracket.transpose(Image.Transpose.FLIP_LEFT_RIGHT), (left + width - 14, 0))
    if formula.kind == "augmented":
        x = left + 16 + sum(widths[:-1])
        ImageDraw.Draw(mask).line((x, 5, x, height - 6), fill=255, width=line_width)
    if prefix:
        mask.paste(prefix, (0, (height - prefix.height) // 2))
    return mask


def render_formula(formula, rng, handwriting_font=None):
    size = rng.randint(17, 26)
    family = rng.choice(("stix", "cm", "dejavuserif"))
    if formula.cells:
        mask = matrix_mask(formula, rng, size, family, handwriting_font)
    else:
        mask = text_mask(formula.latex, size, family)
    margin = rng.randint(14, 23)
    paper = (rng.randint(239, 255), rng.randint(235, 250), rng.randint(220, 249))
    ink = (rng.randint(6, 40), rng.randint(12, 46), rng.randint(15, 75))
    image = Image.new("RGB", (mask.width + 2 * margin, mask.height + 2 * margin), paper)
    draw = ImageDraw.Draw(image)
    if rng.random() < 0.45:
        step = rng.choice((17, 21, 24))
        for x in range(step, image.width, step):
            draw.line((x, 0, x, image.height), fill=(214, 218, 227))
        for y in range(step, image.height, step):
            draw.line((0, y, image.width, y), fill=(214, 218, 227))
    image.paste(ink, (margin, margin), mask)
    return image, paper


def canonical(latex):
    latex = re.sub(r"```(?:latex|tex)?", "", latex.strip(), flags=re.IGNORECASE)
    latex = DISPLAY_COMMANDS.sub("", latex)
    for wrapper in (r"\[", r"\]", r"\(", r"\)", "$", r"\,", r"\!", "~"):
        latex = latex.replace(wrapper, "")
    latex = latex.replace(r"\dfrac", r"\frac").replace(r"\tfrac", r"\frac").replace("−", "-")
    for command, symbol in ((r"\lbrack", "["), (r"\rbrack", "]"),
                            (r"\lvert", "|"), (r"\rvert", "|"), (r"\vert", "|")):
        latex = latex.replace(command, symbol)
    return re.sub(r"\s+", "", latex)


def extract_matrix(latex):
    match = MATRIX_RE.search(latex)
    if not match:
        return None
    environment, columns, body = match.groups()
    if environment in ("array", "matrix", "smallmatrix"):
        left, right = latex[:match.start()], latex[match.end():]
        if columns and "|" in columns:
            environment = "augmented:" + str(columns.index("|"))
        elif left.endswith("|") and right.startswith("|"):
            environment = "vmatrix"
        elif left.endswith("[") and right.startswith("]"):
            environment = "bmatrix"
        elif left.endswith("(") and right.startswith(")"):
            environment = "pmatrix"
    rows = tuple(tuple(row.split("&")) for row in body.removesuffix(r"\\").split(r"\\"))
    return environment, rows


def matrix_metrics(predictions, name):
    hits = total = dimensions = structure = exact = 0
    for row in predictions:
        reference, expected = extract_matrix(canonical(row["reference"]))
        predicted = extract_matrix(canonical(row[name]))
        total += sum(map(len, expected))
        if predicted is None:
            continue
        actual_type, actual = predicted
        dimensions += tuple(map(len, expected)) == tuple(map(len, actual))
        structure += reference == actual_type
        exact += expected == actual
        hits += sum(a == b for expected_row, actual_row in zip(expected, actual)
                    for a, b in zip(expected_row, actual_row))
    size = len(predictions)
    return {"matrix_shape_accuracy": dimensions / size, "matrix_delimiter_accuracy": structure / size,
            "matrix_exact_cells": exact / size, "matrix_cell_accuracy": hits / total}
