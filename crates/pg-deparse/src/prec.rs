//! Where an expression needs parentheses.
//!
//! gram.y gives `a_expr` and `b_expr` with operator precedence
//! declarations (gram.y L825-L903; PostgreSQL 19 has the same ones at
//! L834-L912 at REL_19_0), and Bison resolves each shift/reduce conflict
//! between a rule that could reduce and a token that could be shifted by
//! their levels: the higher wins, and at the same level `%left` reduces,
//! `%right` shifts and `%nonassoc` rejects. A printed operand stays as it
//! is only where the parser makes the decisions that rebuild the tree, and
//! goes in parentheses otherwise.
//!
//! Two decisions involve an operand's text and its neighbours:
//!
//! ```text
//!   a  +  b * c  -  d          the operand "b * c" of "+"
//!      ^      ^  ^
//!      |      |  +-- right: the token after it, "-", must not take
//!      |      |      "c" from "*": the rule "b * c" reduces first
//!      |      +-- the operand's own operator, "*", must be shifted
//!      +-- left: the rule waiting on the left, "a + ...", must not
//!          reduce before "*" is shifted
//! ```
//!
//! An operand's [`Ex`] says what waits on its left and what token follows
//! it, and the printed form's [`Form`] says which operator token comes
//! after its leftmost operand (`first`) and which rule ends with its
//! rightmost operand (`open`). A form fits when Bison shifts its `first`
//! over the waiting rule and reduces its `open` rule before the following
//! token. An operand that stands at the left or right end of its parent's
//! form inherits the parent's left or right neighbour, so each node checks
//! its own operators against the very tokens the parser will compare them
//! with, and a node decides alone, from its parent's context: no pass
//! looks down a chain, which keeps a million-level chain linear.
//!
//! A left-deep chain such as `1 + 1 + ... + 1` prints without
//! parentheses, so its text needs no deeper parser stack than the input
//! did (decision D101). A chain of operators written as `OPERATOR(op)` is
//! the exception: `a OPERATOR(=) b OPERATOR(=) c` prints as `(a = b) = c`.

/// A level of gram.y's precedence declarations, lowest first; 0 is none.
pub(crate) type Level = u8;

/// `%left OR` (gram.y L827).
pub(crate) const OR: Level = 1;
/// `%left AND` (gram.y L828).
pub(crate) const AND: Level = 2;
/// `%right NOT` (gram.y L829).
pub(crate) const NOT: Level = 3;
/// `%nonassoc IS ISNULL NOTNULL` (gram.y L830).
pub(crate) const IS: Level = 4;
/// `%nonassoc '<' '>' '=' LESS_EQUALS GREATER_EQUALS NOT_EQUALS` (gram.y
/// L831).
pub(crate) const CMP: Level = 5;
/// `%nonassoc BETWEEN IN_P LIKE ILIKE SIMILAR NOT_LA` (gram.y L832).
pub(crate) const LIKE: Level = 6;
/// `%nonassoc ESCAPE` (gram.y L833).
pub(crate) const ESCAPE: Level = 7;
/// `%nonassoc IDENT PARTITION RANGE ROWS ... PRECEDING FOLLOWING ...`
/// (gram.y L882-L883), one above `UNBOUNDED NESTED`.
pub(crate) const IDENT: Level = 9;
/// `%left Op OPERATOR` (gram.y L884).
pub(crate) const OP: Level = 10;
/// `%left '+' '-'` (gram.y L885).
pub(crate) const ADD: Level = 11;
/// `%left '*' '/' '%'` (gram.y L886).
pub(crate) const MUL: Level = 12;
/// `%left '^'` (gram.y L887).
pub(crate) const EXP: Level = 13;
/// `%left AT` (gram.y L889).
pub(crate) const AT: Level = 14;
/// `%left COLLATE` (gram.y L890).
pub(crate) const COLLATE: Level = 15;
/// `%right UMINUS` (gram.y L891).
pub(crate) const UMINUS: Level = 16;
/// `%left TYPECAST` (gram.y L894).
pub(crate) const TYPECAST: Level = 19;

/// Not a level: `WITH` or `WITHOUT` follows. gram.y gives the two
/// `IDENT`'s level (L882-L883) for one conflict after an expression:
/// after `x IS JSON` and its optional type, the empty
/// `json_key_uniqueness_constraint_opt` has the lower `UNBOUNDED` (L881,
/// L17147-L17153), so the parser shifts a `WITH` or `WITHOUT` that
/// follows, as the start of `WITH UNIQUE KEYS`. Every other form ends
/// before them, as before a comma, so [`Ex::fits`] reads this as 0, and
/// `IS JSON` without that clause goes in parentheses before them. Only
/// JSON's own functions give this context. The last expression of a query
/// does not know what follows the query, as CREATE TABLE AS's `WITH NO
/// DATA`, and there the writer adds the clause (`Out::open_json`).
pub(crate) const WITH: Level = Level::MAX;

/// The associativity of a level.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Assoc {
    Left,
    Right,
    None,
}

fn assoc(level: Level) -> Assoc {
    match level {
        NOT | UMINUS => Assoc::Right,
        IS | CMP | LIKE | ESCAPE | 8 | IDENT => Assoc::None,
        _ => Assoc::Left,
    }
}

/// The level of an operator printed bare, as the scanner gives its token:
/// the math operators have their own lines, every other operator is `Op`
/// (gram.y L831, L884-L887).
pub(crate) fn binary_level(op: &str) -> Level {
    match op {
        "+" | "-" => ADD,
        "*" | "/" | "%" => MUL,
        "^" => EXP,
        "<" | ">" | "=" | "<=" | ">=" | "<>" => CMP,
        _ => OP,
    }
}

/// What a position takes, or what a form is, besides precedence: each
/// takes the ones before it (`func_expr_windowless` is a `c_expr`, a
/// `c_expr` a `b_expr`, a `b_expr` an `a_expr`).
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub(crate) enum Cat {
    /// `func_expr_windowless`, a function in FROM: a call, a function's
    /// special syntax, or a cast written `CAST(x AS t)`. Parentheses do not
    /// make anything else one.
    Func,
    /// `c_expr`: a name, a constant, a call, anything in brackets.
    C,
    /// `b_expr`: `c_expr`s with the arithmetic and comparison operators,
    /// casts, `IS [NOT] DISTINCT FROM` and `IS [NOT] DOCUMENT` (gram.y
    /// L15456-L15511).
    B,
    /// `a_expr`.
    A,
}

/// The context of an expression: what waits on its left, what follows it,
/// and what may stand there.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Ex {
    /// The level of the rule that waits on the left to reduce, 0 if none.
    pub left: Level,
    /// The level of the token that follows, 0 if it can end no expression
    /// rule (a comma, a bracket, a keyword of the statement).
    pub right: Level,
    pub cat: Cat,
    /// A NOT over the expression, which prints it in its middle: `x IS NOT
    /// JSON`.
    pub not: bool,
}

impl Ex {
    /// A delimited position: after `(`, a comma or a keyword, before `)`,
    /// a comma or a keyword.
    pub const TOP: Ex = Ex {
        left: 0,
        right: 0,
        cat: Cat::A,
        not: false,
    };

    /// A delimited position that takes a `c_expr`.
    pub const C: Ex = Ex {
        left: 0,
        right: 0,
        cat: Cat::C,
        not: false,
    };

    /// A delimited position that takes a `b_expr`.
    pub const B: Ex = Ex {
        left: 0,
        right: 0,
        cat: Cat::B,
        not: false,
    };

    /// A function in FROM.
    pub const FUNC: Ex = Ex {
        left: 0,
        right: 0,
        cat: Cat::Func,
        not: false,
    };

    /// An operand between a waiting rule of level `left` and a token of
    /// level `right`, of the category this context takes. No NOT stands
    /// over it: [`Ex::not`] is for the expression whose context this is,
    /// never for its operands.
    pub const fn at(self, left: Level, right: Level) -> Ex {
        Ex {
            left,
            right,
            cat: self.cat,
            not: false,
        }
    }

    /// Whether `form` can stand here as it is.
    pub fn fits(self, form: Form) -> bool {
        if form.cat > self.cat {
            return false;
        }
        // The waiting rule must not reduce before the form's first
        // operator is shifted.
        if form.first != 0
            && !(form.first > self.left
                || (form.first == self.left && assoc(form.first) == Assoc::Right))
        {
            return false;
        }
        // The form's last rule must reduce before the next token is
        // shifted.
        let right = if self.right == WITH { 0 } else { self.right };
        form.open == 0
            || right == 0
            || form.open > right
            || (form.open == right && assoc(form.open) == Assoc::Left)
    }
}

/// How a printed form meets its neighbours.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Form {
    /// The level of the operator token right after the form's leftmost
    /// operand, 0 if the form begins with a keyword, a prefix operator or
    /// a bracket, where no rule is reduced before it.
    pub first: Level,
    /// The level of the rule that ends with the form's rightmost operand,
    /// 0 if the form ends with a token of its own.
    pub open: Level,
    /// What the form is.
    pub cat: Cat,
}

impl Form {
    /// A `c_expr`.
    pub const ATOM: Form = Form {
        first: 0,
        open: 0,
        cat: Cat::C,
    };

    /// A function, which FROM takes too.
    pub const FUNC: Form = Form {
        first: 0,
        open: 0,
        cat: Cat::Func,
    };

    /// An `a_expr` that begins and ends with tokens of its own
    /// (`DEFAULT`, `(a, b) OVERLAPS (c, d)`).
    pub const CLOSED: Form = Form {
        first: 0,
        open: 0,
        cat: Cat::A,
    };

    /// `x op y` at `level`.
    pub const fn binary(level: Level, cat: Cat) -> Form {
        Form {
            first: level,
            open: level,
            cat,
        }
    }

    /// `op y` at `level`.
    pub const fn prefix(level: Level, cat: Cat) -> Form {
        Form {
            first: 0,
            open: level,
            cat,
        }
    }

    /// `x op ...` whose end is a token of its own (`x IS NULL`, `x::t`,
    /// `x IN (...)`), with `op` at `level`.
    pub const fn postfix(level: Level, cat: Cat) -> Form {
        Form {
            first: level,
            open: 0,
            cat,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn binary_operands_follow_bison() {
        let a = Ex::TOP;
        // "a + b * c": "b * c" right of "+".
        assert!(a.at(ADD, 0).fits(Form::binary(MUL, Cat::B)));
        // "a * (b + c)".
        assert!(!a.at(MUL, 0).fits(Form::binary(ADD, Cat::B)));
        // "a - b - c" is (a - b) - c: the left operand fits, the right
        // one does not.
        assert!(a.at(0, ADD).fits(Form::binary(ADD, Cat::B)));
        assert!(!a.at(ADD, 0).fits(Form::binary(ADD, Cat::B)));
        // "a = b = c" is an error: = is %nonassoc.
        assert!(!a.at(0, CMP).fits(Form::binary(CMP, Cat::B)));
        assert!(!a.at(CMP, 0).fits(Form::binary(CMP, Cat::B)));
    }

    #[test]
    fn prefix_operators_take_no_left_decision() {
        let a = Ex::TOP;
        // "a = NOT b": NOT is lower than =, but nothing reduces before it.
        assert!(a.at(CMP, 0).fits(Form::prefix(NOT, Cat::A)));
        // "(NOT a) = b": NOT a must reduce before "=", and cannot.
        assert!(!a.at(0, CMP).fits(Form::prefix(NOT, Cat::A)));
        // "NOT NOT a", "- -a": %right.
        assert!(a.at(NOT, 0).fits(Form::prefix(NOT, Cat::A)));
        // "-a * b" is (-a) * b.
        assert!(a.at(0, MUL).fits(Form::prefix(UMINUS, Cat::B)));
        // "(-1)::int".
        assert!(!a.at(0, TYPECAST).fits(Form::prefix(UMINUS, Cat::B)));
    }

    #[test]
    fn postfix_forms_are_closed_on_the_right() {
        let a = Ex::TOP;
        // "a IS NULL = b" is (a IS NULL) = b.
        assert!(a.at(0, CMP).fits(Form::postfix(IS, Cat::A)));
        // "a = (b IS NULL)".
        assert!(!a.at(CMP, 0).fits(Form::postfix(IS, Cat::A)));
    }

    #[test]
    fn with_ends_every_form() {
        let a = Ex::TOP;
        // "x IS NOT DISTINCT FROM y WITH ...": no rule takes the WITH, so
        // the form reduces, though IDENT's level is above IS's.
        assert!(a.at(0, WITH).fits(Form::binary(IS, Cat::A)));
        assert!(a.at(0, WITH).fits(Form::prefix(NOT, Cat::A)));
        assert!(a.at(0, WITH).fits(Form::postfix(IS, Cat::A)));
        // The left side is unchanged: "a + (b * c)" is "a + b * c".
        assert!(a.at(ADD, WITH).fits(Form::binary(MUL, Cat::B)));
        assert!(!a.at(MUL, WITH).fits(Form::binary(ADD, Cat::B)));
    }

    #[test]
    fn positions_take_their_category_and_those_inside_it() {
        assert!(Ex::C.fits(Form::ATOM));
        assert!(Ex::C.fits(Form::FUNC));
        assert!(!Ex::C.fits(Form::postfix(TYPECAST, Cat::B)));
        assert!(Ex::B.fits(Form::postfix(TYPECAST, Cat::B)));
        assert!(!Ex::B.fits(Form::CLOSED));
        assert!(!Ex::FUNC.fits(Form::ATOM));
    }
}
