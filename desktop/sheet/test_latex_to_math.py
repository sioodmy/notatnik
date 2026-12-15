import unittest

from latex_to_math import classify_and_parse, latex_to_math, looks_like_math_candidate
from polish_ocr import correct_polish


class LatexToMathTests(unittest.TestCase):
    def test_latex_conversions(self):
        cases = [
            (r"$$x^{2}-5 x+6=0$$", "x^2-5x+6=0"),
            (r"$$R = 4 \mathrm{k} \Omega$$", "R = 4kOhm"),
            (r"$$\frac{12\,\mathrm{V}}{4\,\mathrm{k}\Omega}$$", "(12V)/(4kOhm)"),
            ("/frac{3}{2}", "(3)/(2)"),
            (r"$$\int_{0}^{3} x^{2} \, d x$$", "int_0^3 x^2 dx"),
            (r"$$\int 0^{3} x^{2} d x$$", "int_0^3 x^2 dx"),
            (r"$$\frac{d}{dx} \sin^{2}(x)$$", "d/dx (sin(x))^2"),
            (r"$$\frac{d^{2}}{dx^{2}} x^{4}$$", "d^2/dx^2 x^4"),
            (r"$$\frac{dy}{dt} = -2y$$", "y'(t) = -2y"),
            (r"$$\lim_{x \to 0} \frac{\sin x}{x}$$", "lim x->0 (sin(x))/(x)"),
            (r"$$\sum_{k=1}^{\infty} \frac{1}{k^{2}}$$", "sum k=1..oo (1)/(k^2)"),
            (r"$$1\mathrm{k}\Omega \parallel 500\Omega$$", "1kOhm || 500ohm"),
            (r"$$230 \angle 30^{\circ}$$", "230 ∠ 30°"),
            (r"$$\begin{bmatrix} 2 & 1 \\ 1 & 2 \end{bmatrix}^{-1}$$", "[[2, 1], [1, 2]]^(-1)"),
            (r"$$\begin{vmatrix} 2 & 1 \\ 1 & 2 \end{vmatrix}$$", "det [[2, 1], [1, 2]]"),
            (r"$$\begin{cases} 2x + y = 5 \\ x - y = 1 \end{cases}$$", "2x + y = 5, x - y = 1"),
        ]
        for raw, expected in cases:
            with self.subTest(raw=raw):
                self.assertEqual(latex_to_math(raw), expected)

    def test_trained_matrix_formats_reach_the_canvas(self):
        tex = r"\left[\begin{array}{cc|c}1 & -2 & 3{,}5 \\ 4 & 0 & 7\end{array}\right]"
        result = classify_and_parse("[[1, -2, 3.5], [4, 0, 7]]", tex)
        item = result["items"][0]
        self.assertEqual(item["formula"], "[[1, -2, 3.5], [4, 0, 7]]")
        self.assertEqual(item["sourceLatex"], tex)
        self.assertTrue(looks_like_math_candidate("[[1, -2], [4, 0]]"))

        matrix = r"A^T=\begin{bmatrix}1 & 2 \\ 3 & 4\end{bmatrix}"
        derivative = r"\frac{\partial f}{\partial x}(10,3)=8"
        for formula in (matrix, derivative):
            with self.subTest(formula=formula):
                result = classify_and_parse("", formula, mode="math")
                self.assertEqual(result["items"], [{"kind": "latex", "sourceLatex": formula}])
        broken = classify_and_parse("", r"\begin{bmatrix}1 & ? \\ 3 & 4\end{bmatrix}", mode="math")
        self.assertEqual(broken["decision"], "unrecognized_math")

    def test_end_to_end_sympy_classification(self):
        # Trailing '=' handwritten calculation!
        r = classify_and_parse(r"12V / 4kΩ =", r"$$\frac{12\,\mathrm{V}}{4\,\mathrm{k}\Omega} =$$")
        self.assertEqual(r["decision"], "math")
        self.assertEqual(r["items"][0]["computed"]["value"], "3*milliampere")

        # Chained context from existing formulas on the sheet!
        r2 = classify_and_parse(
            "U = I R",
            r"$$U = I \cdot R$$",
            existing_formulas=["R = 4 kOhm", "U = 12 V"],
        )
        self.assertEqual(r2["decision"], "math")
        self.assertEqual(r2["items"][0]["computed"]["value"], "3*milliampere")

        # Integral with GLM-OCR missing underscore quirk!
        r3 = classify_and_parse(r"$ \int0^{3} x^{2} dx $", r"$$\int 0^{3} x^{2} d x$$")
        self.assertEqual(r3["decision"], "math")
        self.assertEqual(r3["items"][0]["computed"]["value"], "9")

        # Coupled system across two lines
        r4 = classify_and_parse("2x + y = 5\nx - y = 1", r"$$2x + y = 5 \\ x - y = 1$$")
        self.assertEqual(r4["decision"], "math")
        self.assertEqual(len(r4["items"]), 1)
        self.assertEqual(r4["items"][0]["computed"]["value"], "{x=2, y=1}")

        # Multi-line definitions + equation split into separate linked math cells!
        r5 = classify_and_parse(
            "R = 4 kΩ\nU = 12 V\nU = I * R",
            r"$$R = 4\mathrm{k}\Omega \\ U = 12\mathrm{V} \\ U = I \cdot R$$",
        )
        self.assertEqual(r5["decision"], "math")
        self.assertEqual(len(r5["items"]), 3)
        self.assertTrue(r5["items"][0]["computed"].get("isDefinition"))
        self.assertTrue(r5["items"][1]["computed"].get("isDefinition"))
        self.assertEqual(r5["items"][2]["computed"]["value"], "3*milliampere")

        # Derivative & Limit & Matrix inverse
        r6 = classify_and_parse(r"d/dx sin^2(x)", r"$$\frac{d}{dx}\sin^{2}(x)$$")
        self.assertEqual(r6["decision"], "math")
        self.assertEqual(r6["items"][0]["computed"]["value"], "2*sin(x)*cos(x)")

        r7 = classify_and_parse(r"det [[2,1],[1,2]]", r"$$\begin{vmatrix} 2 & 1 \\ 1 & 2 \end{vmatrix}$$")
        self.assertEqual(r7["decision"], "math")
        self.assertEqual(r7["items"][0]["computed"]["value"], "3")

        # RLC impedance
        r8 = classify_and_parse(
            r"47Ω + j*(2π*1kHz*10mH - 1/(2π*1kHz*1uF))",
            r"$$47\Omega + j\left(2\pi \cdot 1\mathrm{kHz} \cdot 10\mathrm{mH} - \frac{1}{2\pi \cdot 1\mathrm{kHz} \cdot 1\mu\mathrm{F}}\right)$$",
        )
        self.assertEqual(r8["decision"], "math")
        self.assertIn("96.32", r8["items"][0]["computed"]["approxLatex"])

    def test_polish_prose_never_false_positive_math(self):
        for prose in [
            "Prawo Ohma: napięcie i prąd",
            "Notatki z wykładu",
            "Zadanie domowe",
            "Fizyka - elektrodynamika",
            "Zmierzono impedancję cewki i\nindukcyjność kondensatora przy\nczęstotliwości 50 Hz.",
            "Zmierzono rezystancję\nprzewodu 4,7 kΩ.",
            "2026-12-13",
            "- kupić rezystory",
            "Hello world",
        ]:
            with self.subTest(prose=prose):
                r = classify_and_parse(prose)
                self.assertEqual(r["decision"], "text")
                self.assertEqual(r["items"][0]["kind"], "text")

    def test_multiline_prose_keeps_a_separate_unit_calculation(self):
        result = classify_and_parse("Pomiary napięcia i prądu\n12 V / 3 A")
        self.assertEqual(result["decision"], "mixed")

    def test_mixed_label_and_math(self):
        r = classify_and_parse("Prawo Ohma: U = I * R", existing_formulas=["R = 4 kOhm", "U = 12 V"])
        self.assertEqual(r["decision"], "mixed")
        self.assertEqual(len(r["items"]), 2)
        self.assertEqual(r["items"][0], {"kind": "text", "text": "Prawo Ohma:"})
        self.assertEqual(r["items"][1]["kind"], "math")
        self.assertEqual(r["items"][1]["computed"]["value"], "3*milliampere")

        r2 = classify_and_parse("Zadanie 1:\nx^2 - 5x + 6 = 0")
        self.assertEqual(r2["decision"], "mixed")
        self.assertEqual(r2["items"][0]["text"], "Zadanie 1:")
        self.assertEqual(r2["items"][1]["computed"]["value"], "2, 3")

    def test_unit_suffix_detection(self):
        r = classify_and_parse("in mA")
        self.assertEqual(r["decision"], "unit_suffix")
        self.assertEqual(r["items"][0]["suffix"], "in mA")

        self.assertTrue(looks_like_math_candidate("x^2 - 4 = 0"))
        self.assertFalse(looks_like_math_candidate("Notatki z wykładu"))

    def test_integral_ocr_variants_and_missing_bounds(self):
        for raw in (
            "/int_0^3 x^2 dx",
            "∫₀³ x² dx",
            r"\int\limits^{3}_{0}x^{2}\mathrm{d}x",
            r"$$ S _ {0} ^ {3} x ^ {2} d x $$",
        ):
            with self.subTest(raw=raw):
                result = classify_and_parse(raw)
                self.assertEqual(result["decision"], "math")
                computed = result["items"][0]["computed"]
                self.assertEqual(computed["value"], "9")
                self.assertEqual(computed["inputLatex"], r"\int_{0}^{3} x^{2}\,dx")

        result = classify_and_parse(r"\int x^2\,dx")
        self.assertEqual(result["items"][0]["computed"]["value"], "x**3/3")
        for raw in ("/int", r"\int dx", r"\int_0 x^2 dx", r"\int^{3}x^2 dx", r"\frac{3}{}"):
            for mode in ("auto", "math", "text"):
                with self.subTest(raw=raw, mode=mode):
                    self.assertEqual(
                        classify_and_parse(raw, mode=mode),
                        {"decision": "unrecognized_math", "items": []},
                    )

    def test_formula_pass_does_not_drop_polish_heading(self):
        result = classify_and_parse("Średnia prędkość:\n2 + 3", r"$$2 + 3$$")
        self.assertEqual(result["decision"], "mixed")
        self.assertEqual(result["items"][0]["text"], "Średnia prędkość:")
        self.assertEqual(result["items"][1]["computed"]["value"], "5")

        sentence = "Średnia prędkość wynosi 5 m/s"
        result = classify_and_parse(sentence, r"$$5\mathrm{m/s}$$")
        self.assertEqual(result["items"], [{"kind": "text", "text": sentence}])

    def test_polish_ocr_corrects_character_confusions(self):
        for source, expected in (
            ("Oblicz catkę i zapisz wynik", "Oblicz całkę i zapisz wynik"),
            ("Prąd ptynie w obwodzie", "Prąd płynie w obwodzie"),
            ("Żródто swiatta jest blizej", "Źródło światła jest bliżej"),
            ("później wrócę do szkoty", "później wrócę do szkoły"),
            ("Pochodna częstkowa względem x", "Pochodna cząstkowa względem x"),
            ("W zakresie sprzęystym oblicz odkształcenie", "W zakresie sprężystym oblicz odkształcenie"),
            ("Niepewność pomiarowa wynosi ±0,03 V.", "Niepewność pomiarowa wynosi ±0,03 V."),
            ("Druga harmoniczna sygnału występuje przy częstotliwości 2 kHz.", "Druga harmoniczna sygnału występuje przy częstotliwości 2 kHz."),
            ("Wspólnie z Sultanem zapisaliśmy wynik w `spetnia test`.", "Wspólnie z Sultanem zapisaliśmy wynik w `spetnia test`."),
            ("Napiecie", "Napięcie"),
            ("Piszemy na ławce:\nR = 4 kOhm", "Piszemy na ławce:\nR = 4 kOhm"),
            ("Rozdział: https://example.com/szkoly", "Rozdział: https://example.com/szkoly"),
            ("Hello world", "Hello world"),
        ):
            with self.subTest(source=source):
                self.assertEqual(correct_polish(source), expected)


if __name__ == "__main__":
    unittest.main()
