import unittest
from math_engine import calculate, calculate_scoped


class WorksheetTests(unittest.TestCase):
    def values(self, *lines):
        return [r.get("value", r.get("error")) for r in calculate(lines)]

    def test_circuit_with_shared_variables(self):
        self.assertEqual(
            self.values("R := 4*kOhm", "to(12*volt/R, ampere)")[-1], "3*ampere/1000"
        )
        self.assertEqual(
            self.values("R := 4*kOhm", "to(12*volt/R, mA)")[-1], "3*milliampere"
        )
        self.assertEqual(self.values("imp := 3+4*j", "abs(imp)")[-1], "5")

    def test_natural_wolfram_variables_and_auto_equation_solving(self):
        # Assign with `=`, then solve an equation using known variables!
        res = calculate(
            [
                "R = 4 kOhm",
                "U = 12 V",
                "U = I * R",
            ]
        )
        self.assertTrue(res[0].get("isDefinition"))
        self.assertTrue(res[1].get("isDefinition"))
        self.assertEqual(res[2]["value"], "3*milliampere")
        self.assertIn("I =", res[2]["latex"])

        # Quadratic, linear, system of equations, and ODE with zero boilerplate!
        eqs = calculate(
            [
                "x^2 - 5x + 6 = 0",
                "2x + y = 5, x - y = 1",
                "y' = -2y",
                "solve a*x + b = 0 for x",
            ]
        )
        self.assertEqual(eqs[0]["value"], "2, 3")
        self.assertEqual(eqs[1]["value"], "{x=2, y=1}")
        self.assertIn("exp(-2*t)", eqs[2]["value"])
        self.assertEqual(eqs[3]["value"], "-b/a")

    def test_wolfram_fallback_keeps_the_worksheet_scope(self):
        results = calculate([
            "a := 3",
            {"source": "area = Integrate[a*x, {x, 0, 2}]", "fallback": "area = integrate(a*x, (x, 0, 2))"},
            "area/2",
            {"source": "lim x/|x| as x->0+", "fallback": "limit_above(x/Abs(x), x, 0)",
             "latex": r"\lim_{x\to 0^{+}} \frac{x}{|x|}"},
            {"source": "sin^2 x", "fallback": "sin(x)^2", "prefer": True},
        ])
        self.assertEqual([r["value"] for r in results], ["3", "6", "3", "1", "sin(x)**2"])
        self.assertTrue(results[3]["inputLatex"].startswith(r"\lim"))

    def test_natural_units_parallel_phasor_and_auto_simplification(self):
        res = calculate(
            [
                "12V / 4kOhm",
                "12V / 4kOhm in A",
                "36 km/h in m/s",
                "47Ω + j*(2π*1kHz*10mH - 1/(2π*1kHz*1uF))",
                "1kΩ || 500Ω",
                "230 ∠ 30°",
                "|3 + 4j|",
                "5!",
            ]
        )
        self.assertEqual(res[0]["value"], "3*milliampere")
        self.assertEqual(res[1]["value"], "3*ampere/1000")
        self.assertEqual(res[2]["value"], "10*meter/second")
        self.assertIn("96.32", res[3]["approxLatex"])
        self.assertIn("107.18", res[3]["polarLatex"])
        self.assertEqual(res[4]["value"], "1000*ohm/3")
        self.assertIn("230", res[5]["polarLatex"])
        self.assertEqual(res[6]["value"], "5")
        self.assertEqual(res[7]["value"], "120")

    def test_natural_calculus_matrices_and_plots(self):
        res = calculate(
            [
                "d/dx sin(x)^2",
                "d^2/dx^2 x^4",
                "int_0^3 x^2 dx",
                "int x^2 from 0 to 3",
                "lim x->0 sin(x)/x",
                "sum k=1..oo 1/k^2",
                "laplace exp(-2t)",
                "ilaplace 1/(s+2)",
                "[[2, 1], [1, 2]]^-1",
                "det [[2, 1], [1, 2]]",
                "[[1, 2], [3, 4]]^T",
                "plot sin(x), cos(x) from -pi to pi",
                "plot x^2 - 4",
            ]
        )
        self.assertEqual(res[0]["value"], "2*sin(x)*cos(x)")
        self.assertEqual(res[1]["value"], "12*x**2")
        self.assertEqual(res[2]["value"], "9")
        self.assertEqual(res[3]["value"], "9")
        self.assertEqual(res[4]["value"], "1")
        self.assertEqual(res[5]["value"], "pi**2/6")
        self.assertEqual(res[6]["value"], "1/(s + 2)")
        self.assertIn("exp(-2*t)", res[7]["value"])
        self.assertEqual(res[8]["value"], "Matrix([[2/3, -1/3], [-1/3, 2/3]])")
        self.assertEqual(res[9]["value"], "3")
        self.assertEqual(res[10]["value"], "Matrix([[1, 3], [2, 4]])")
        self.assertEqual(len(res[11]["plot"]["series"]), 2)
        self.assertIn("points", res[12]["plot"])

    def test_incompatible_units(self):
        for line in ["meter+second", "to(volt, henry)", "sin(1*meter)"]:
            self.assertIn("error", calculate([line])[0])
        self.assertEqual(self.values("to(10*mA*4*kOhm, volt)"), ["40*volt"])
        self.assertEqual(self.values("to(36*km/hour, meter/second)"), ["10*meter/second"])

    def test_user_defined_functions_with_eq_or_colon_eq(self):
        res = calculate(
            [
                "f(x) = 2x^2 + 3x",
                "f(4)",
                "d/dx f(x)",
                "int_0^2 f(x) dx",
            ]
        )
        self.assertTrue(res[0].get("isDefinition"))
        self.assertEqual(res[1]["value"], "44")
        self.assertEqual(res[2]["value"], "4*x + 3")
        self.assertEqual(res[3]["value"], "34/3")

    def test_linear_system_matrix_and_vector_calculus(self):
        self.assertEqual(
            self.values("linear(Matrix([[2,1],[1,-1]]), Matrix([5,1]))"),
            ["Matrix([[2], [1]])"],
        )
        self.assertEqual(self.values("linsolve([2*x+y-5,x-y-1], x,y)"), ["{(2, 1)}"])
        self.assertEqual(
            self.values("grad(x^2*y + z, [x, y, z])"),
            ["Matrix([[2*x*y], [x**2], [1]])"],
        )
        self.assertEqual(
            self.values("curl([y, -x, 0], [x, y, z])"),
            ["Matrix([[0], [0], [-2]])"],
        )

    def test_invalid_worksheet(self):
        for bad in [
            "sin.__class__",
            "open('a')",
            "lambda: 5",
            "[1]*10^9",
            "j := 2",
            "x^",
        ]:
            with self.subTest(bad=bad):
                result = calculate([bad, "2+2"])
                self.assertIn("error", result[0])
                self.assertEqual(result[1]["value"], "4")
        self.assertIn("error", calculate(["r := sin(", "r + 1"])[1])

    def test_scoped_isolation_between_marker_sections(self):
        scoped = calculate_scoped(
            [
                ["x = 5", "x + 1"],
                ["x^2 - 4 = 0"],
                ["R = 4 kOhm", "12V / R"],
            ]
        )
        self.assertEqual(scoped[0][0]["value"], "5")
        self.assertEqual(scoped[0][1]["value"], "6")
        # Scope 1 must not see x = 5 from scope 0; x^2 - 4 = 0 solves normally
        self.assertEqual(scoped[1][0]["value"], "-2, 2")
        self.assertEqual(scoped[2][1]["value"], "3*milliampere")
