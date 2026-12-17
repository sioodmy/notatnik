use mathtosvg::{
    Expr, Parser,
    ast::{Fence, IntegralKind, LimitDir, RelOp},
    to_latex,
};
use serde::Serialize;

#[derive(Serialize)]
pub(super) struct WorksheetFormula<'a> {
    source: &'a str,
    fallback: Option<String>,
    latex: Option<String>,
    prefer: bool,
}

impl<'a> WorksheetFormula<'a> {
    pub fn new(source: &'a str) -> Self {
        let mut formula = Self {
            source,
            fallback: None,
            latex: None,
            prefer: false,
        };
        let conversion = notatnik_core::inline_math::with_formula_stack(source, || {
            let (assignment, expression) = source
                .split_once(":=")
                .map_or((None, source), |(name, rhs)| (Some(name), rhs));
            let expr = Parser::new(expression).parse().ok()?;
            let lowered = lower(&expr)?;
            if lowered == expression.trim() {
                return None;
            }
            let prefer = has_function_scripts(&expr);
            let fallback = match assignment {
                Some(name) => format!("{} := {lowered}", name.trim()),
                None => lowered,
            };
            let latex = (assignment.is_none() && !matches!(expr, Expr::Rel(..) | Expr::Seq(_)))
                .then(|| to_latex(&expr));
            Some((fallback, latex, prefer))
        });
        if let Some((fallback, latex, prefer)) = conversion {
            formula.fallback = Some(fallback);
            formula.latex = latex;
            formula.prefer = prefer;
        }
        formula
    }
}

// The worksheet parser reads a scripted name like sin^2 as a symbol
// raised to a power. Here it is the value of the function that is squared.
fn has_function_scripts(expr: &Expr) -> bool {
    use Expr::*;
    match expr {
        Func {
            sub, power, args, ..
        } => sub.is_some() || power.is_some() || args.iter().any(has_function_scripts),
        Add(a, b) | Sub(a, b) | Mul(a, b) | Times(a, b) | Div(a, b) | Pow(a, b) => {
            has_function_scripts(a) || has_function_scripts(b)
        }
        Fenced(_, items) => items.iter().any(has_function_scripts),
        Neg(x)
        | Pos(x)
        | Sqrt(x)
        | Integral { body: x, .. }
        | Limit { body: x, .. }
        | Derivative { body: Some(x), .. }
        | BigOp { body: x, .. } => has_function_scripts(x),
        _ => false,
    }
}

fn lower_all(values: &[Expr]) -> Option<String> {
    Some(
        values
            .iter()
            .map(lower)
            .collect::<Option<Vec<_>>>()?
            .join(", "),
    )
}

fn bounds(var: &Expr, low: &Expr, high: &Expr) -> Option<String> {
    Some(format!(
        "({}, {}, {})",
        lower(var)?,
        lower(low)?,
        lower(high)?
    ))
}

fn lower(expr: &Expr) -> Option<String> {
    use Expr::*;
    let binary = |a: &Expr, sign, b: &Expr| Some(format!("({}{sign}{})", lower(a)?, lower(b)?));
    let tuple = |values: &[Expr]| Some(format!("[{}]", lower_all(values)?));
    Some(match expr {
        Number(value) | Text(value) => value.clone(),
        Var(name) => match name.as_str() {
            "Pi" => "pi".into(),
            "E" => "e".into(),
            "I" => "i".into(),
            "Infinity" | "infinity" | "infty" => "oo".into(),
            _ => name.clone(),
        },
        Add(a, b) => return binary(a, "+", b),
        Sub(a, b) => return binary(a, "-", b),
        Times(a, b)
            if matches!(
                (&**a, &**b),
                (Fenced(Fence::Brace, _), Fenced(Fence::Brace, _))
            ) =>
        {
            format!("dot({}, {})", lower(a)?, lower(b)?)
        }
        Mul(a, b) | Times(a, b) => return binary(a, "*", b),
        Div(a, b) => return binary(a, "/", b),
        Pow(a, b) => return binary(a, "^", b),
        Cross(a, b) => format!("cross({}, {})", lower(a)?, lower(b)?),
        Neg(a) => format!("(-{})", lower(a)?),
        Pos(a) => format!("(+{})", lower(a)?),
        Rel(a, RelOp::Eq, b) => format!("{} = {}", lower(a)?, lower(b)?),
        Rel(a, op, b) => {
            let comparison = match op {
                RelOp::Ne => "!=",
                RelOp::Lt => "<",
                RelOp::Le => "<=",
                RelOp::Gt => ">",
                RelOp::Ge => ">=",
                _ => return None,
            };
            return binary(a, comparison, b);
        }
        Cases(rows) => {
            let rows = rows
                .iter()
                .map(|(value, condition)| {
                    let condition = match condition {
                        Some(Rel(a, RelOp::Eq, b)) => format!("Eq({}, {})", lower(a)?, lower(b)?),
                        Some(expr) => lower(expr)?,
                        None => "1".into(),
                    };
                    Some(format!("({}, {condition})", lower(value)?))
                })
                .collect::<Option<Vec<_>>>()?;
            format!("Piecewise({})", rows.join(", "))
        }
        Seq(values) => lower_all(values)?,
        Subscript(base, sub)
            if matches!(&**base, Var(_)) && matches!(&**sub, Var(_) | Number(_)) =>
        {
            format!("{}_{}", lower(base)?, lower(sub)?)
        }
        Factorial(a) => format!("factorial({})", lower(a)?),
        Percent(a) => format!("({}/100)", lower(a)?),
        Degree(a) => format!("({}*degree)", lower(a)?),
        Fenced(Fence::Paren, values) if values.len() == 1 => format!("({})", lower(&values[0])?),
        Fenced(Fence::Abs | Fence::Norm | Fence::Floor | Fence::Ceil, values)
            if values.len() == 1 =>
        {
            let Fenced(fence, _) = expr else {
                unreachable!()
            };
            let name = match fence {
                Fence::Abs => "Abs",
                Fence::Norm => "norm",
                Fence::Floor => "floor",
                _ => "ceiling",
            };
            format!("{name}({})", lower(&values[0])?)
        }
        Fenced(Fence::Brace | Fence::Bracket, values) => return tuple(values),
        Func {
            name,
            args,
            sub,
            power,
            primes: 0,
        } => {
            let builtin = name.to_ascii_lowercase();
            let name = match builtin.as_str() {
                "arcsin" => "asin",
                "arccos" => "acos",
                "arctan" => "atan",
                "arcsinh" => "asinh",
                "arccosh" => "acosh",
                "arctanh" => "atanh",
                "abs" => "Abs",
                "sin" | "cos" | "tan" | "cot" | "sec" | "csc" | "asin" | "acos" | "atan"
                | "sinh" | "cosh" | "tanh" | "exp" | "ln" | "log" | "det" | "norm" => &builtin,
                _ => name.as_str(),
            };
            let mut args = lower_all(args)?;
            if let Some(sub) = sub {
                if name != "log" {
                    return None;
                }
                args.push_str(&format!(", {}", lower(sub)?));
            }
            let call = format!("{name}({args})");
            if let Some(power) = power {
                format!("({call}^{})", lower(power)?)
            } else {
                call
            }
        }
        Sqrt(a) => format!("sqrt({})", lower(a)?),
        Root(index, a) => format!("real_root({}, {})", lower(a)?, lower(index)?),
        Binomial(a, b) => format!("binomial({}, {})", lower(a)?, lower(b)?),
        Matrix { rows, fence } => {
            let rows = rows
                .iter()
                .map(|row| tuple(row))
                .collect::<Option<Vec<_>>>()?
                .join(", ");
            match fence {
                Fence::Abs => format!("det([{rows}])"),
                Fence::Norm => format!("norm([{rows}])"),
                _ => format!("[{rows}]"),
            }
        }
        Limit {
            var,
            target,
            dir,
            body,
        } => {
            let function = match dir {
                LimitDir::Above => "limit_above",
                LimitDir::Below => "limit_below",
                LimitDir::Both => "limit_both",
            };
            format!(
                "{function}({}, {}, {})",
                lower(body)?,
                lower(var)?,
                lower(target)?
            )
        }
        Derivative {
            vars,
            body: Some(body),
            ..
        } => {
            let mut args = vec![lower(body)?];
            for (var, order) in vars {
                args.push(format!("({}, {})", lower(var)?, lower(order)?));
            }
            format!("diff({})", args.join(", "))
        }
        Integral {
            kind: IntegralKind::Single | IntegralKind::Double | IntegralKind::Triple,
            vars,
            body,
        } => {
            let mut args = vec![lower(body)?];
            // SymPy integrates from the innermost iterator out.
            for iterator in vars.iter().rev() {
                let v = &iterator.var;
                args.push(match (&iterator.lower, &iterator.upper) {
                    (Some(low), Some(high)) => bounds(v, low, high)?,
                    (None, None) => lower(v)?,
                    _ => return None,
                });
            }
            format!("integrate({})", args.join(", "))
        }
        BigOp {
            op,
            var: Some(var),
            lower: Some(low),
            upper: Some(high),
            body,
        } => {
            let name = match op {
                mathtosvg::ast::BigOp::Sum => "summation",
                mathtosvg::ast::BigOp::Product => "product",
            };
            format!("{name}({}, {})", lower(body)?, bounds(var, low, high)?)
        }
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lowers_wolfram_notation_to_calls_the_worksheet_evaluator_accepts() {
        for (source, expected) in [
            (
                "Integrate[x + 2y, {x, 0, 1}, {y, 0, x}]",
                "integrate((x+(2*y)), (y, 0, x), (x, 0, 1))",
            ),
            ("D[x^3, {x, 2}]", "diff((x^3), (x, 2))"),
            ("lim x/|x| as x->0+", "limit_above((x/Abs(x)), x, 0)"),
            (
                "Sum[1/n^2, {n, 1, Infinity}]",
                "summation((1/(n^2)), (n, 1, oo))",
            ),
            ("Dot[{1,2}, {3,4}]", "dot([1, 2], [3, 4])"),
        ] {
            let item = WorksheetFormula::new(source);
            assert_eq!(item.fallback.as_deref(), Some(expected), "{source}");
            assert!(item.latex.is_some(), "{source}");
        }
        assert!(WorksheetFormula::new("sin^2 x").prefer);
        assert_eq!(
            WorksheetFormula::new("area := Integrate[x, {x, 0, 2}]")
                .fallback
                .as_deref(),
            Some("area := integrate(x, (x, 0, 2))")
        );
    }
}
