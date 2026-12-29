//! The application services and the handlers' islands as a typed tree (generators R2).
//!
//! The services rules ([`crate::services`]) translate the app's own classes and the "islands" a
//! handler hands them (PHP expressions and statements over PHP values) into this tree. It says
//! what PHP does, with the types the translator decided, never how one language spells it: a
//! copy of a value read from a variable ([`ExprKind::Owned`]), an object into an interface slot
//! ([`ExprKind::Upcast`]), PHP's `strict_types` check of an untyped value
//! ([`ExprKind::FromValue`]), PHP's truthiness ([`ExprKind::Truthy`]), the runtime's functions by
//! a stable name ([`RtFn`]). A target prints it over its own runtime of PHP's value semantics:
//! the Rust target over `php_rt` (`target/services.rs`).
//!
//! References name PHP: a variable is its PHP name, a class its fully qualified name, a method
//! or a property its PHP name. Classes, methods and properties also carry the identifier the
//! analysis chose for them ([`ClassRef::name`], [`Member::name`]: unique in their scope); a
//! target may use it or derive its own from the PHP name.
//!
//! The tree is self-contained: every type and every reference to a class carries what a printer
//! needs to know about the class ([`ClassRef`]), so an island can be printed anywhere.

use serde::Serialize;

use crate::report::Gap;

// ---------------------------------------------------------------------------------------------
// Classes and types
// ---------------------------------------------------------------------------------------------

/// What kind of PHP class a [`ClassRef`] names.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum ClassKind {
    /// A class: its objects are values the translated code copies.
    Class,
    /// An interface: a slot of this type holds an object of any class that implements it.
    Interface,
    /// An enum: a case is a plain value.
    Enum,
    /// A class the services rules don't know (no rule produces one; kept so a printer has a
    /// defined answer).
    Unknown,
}

/// One of the app's classes, interfaces or enums, as every node that names one carries it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ClassRef {
    /// The PHP class (`App\Services\Odds\Ladder`).
    pub fqn: String,
    pub kind: ClassKind,
    /// The namespace's module (`services_odds` for `App\Services\Odds`): the classes of one PHP
    /// namespace are printed together.
    pub module: String,
    /// The type's identifier, unique among the app's services (`Ladder`, `Ladder2` when two
    /// namespaces have a `Ladder`).
    pub name: String,
    /// A method of the class (or of an interface's classes) changes its object
    /// (`$this->x = ..`): PHP shares objects by handle, so an object of this class is passed by
    /// mutable reference.
    pub mutable: bool,
}

/// A method or a property: its PHP name and the identifier the analysis chose (unique in its
/// class).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Member {
    pub php: String,
    pub name: String,
}

/// The type the translator gave a value. PHP's own types where they are typed (`int` is a
/// 64-bit integer, `string` PHP's bytes), [`Ty::Value`] for PHP's untyped values (arrays,
/// `mixed`, an untyped variable: an ordered map with PHP's copy-on-write value semantics, or any
/// scalar).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub enum Ty {
    Int,
    Float,
    Str,
    Bool,
    Value,
    /// `null` before it meets a slot.
    Null,
    /// A method that returns nothing.
    Void,
    /// An expression that never yields (it throws).
    Never,
    /// An object of one of the app's classes, an interface's object, an enum's case.
    Obj(ClassRef),
    /// `?T`: the value or null.
    Opt(Box<Ty>),
}

// ---------------------------------------------------------------------------------------------
// Expressions
// ---------------------------------------------------------------------------------------------

/// An expression with the type the translator decided for it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Expr {
    pub kind: ExprKind,
    pub ty: Ty,
}

impl Expr {
    /// Whether the expression names a storage place (a variable, `$this`, a property, the value
    /// an [`ExprKind::Elvis`] holds): reading it as a value of its own is a copy
    /// ([`ExprKind::Owned`]).
    pub fn is_place(&self) -> bool {
        matches!(
            self.kind,
            ExprKind::Var(_) | ExprKind::This | ExprKind::Prop { .. } | ExprKind::Bound
        )
    }
}

/// A PHP constant the runtime defines (`PHP_INT_MAX`); the integer ones a translation folds to
/// literals are [`ExprKind::Int`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum PhpConst {
    IntMax,
    IntMin,
    FloatEpsilon,
    FloatMax,
    /// `M_PI`.
    Pi,
    /// `MT_RAND_MT19937`, `mt_srand()`'s default mode.
    MtRandMt19937,
    MtRandPhp,
}

/// A class constant, by its value's kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum ConstKind {
    /// A string constant (the expression is PHP's bytes of it).
    Str,
    /// An int, float or bool constant (the expression's type says which).
    Scalar,
    /// Any other constant (an array): the class computes it when it is read.
    Array,
}

/// `&&`, `||`, `xor` over booleans.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum LogicOp {
    And,
    Or,
    Xor,
}

/// `+`, `-`, `*` over floats (the translator decided both operands are numbers).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum ArithOp {
    Add,
    Sub,
    Mul,
}

/// A comparison of two values the translator typed the same way (numbers, an enum's cases).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum CmpOp {
    Eq,
    Lt,
    Le,
    Gt,
    Ge,
}

/// `&`, `|`, `^` over integers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum BitOp {
    And,
    Or,
    Xor,
}

/// `abs()`, `floor()`, `ceil()` of a float.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum FloatFn {
    Abs,
    Floor,
    Ceil,
}

/// An expression.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub enum ExprKind {
    // -- literals
    /// A string literal (also `C::class` and `PHP_EOL`).
    Str(String),
    Int(i64),
    Float(f64),
    Bool(bool),
    /// `null`.
    Null,
    /// An integer operand of a runtime function that takes it without a declared type (the
    /// `0` of `0 - $x`, the `1` of `+$x` as `$x * 1`).
    RawInt(i64),
    Const(PhpConst),

    // -- places and reads
    /// A variable (its PHP name, no `$`), an island's operand (`cognate_i0`), or a name the
    /// translation binds (`cognate_booted`).
    Var(String),
    /// `$this`.
    This,
    /// `$object->property`.
    Prop {
        object: Box<Expr>,
        field: Member,
    },
    /// A nullable variable PHP's flow has proved non-null here (after `if ($x === null) {
    /// throw ..; }`): its value.
    NonNull(Box<Expr>),
    /// `Enum::Case`.
    EnumCase {
        class: ClassRef,
        case: String,
    },
    /// `$case->value` of a backed enum.
    EnumValue(Box<Expr>),
    /// `Class::CONSTANT`.
    ClassConst {
        class: ClassRef,
        name: String,
        kind: ConstKind,
    },

    // -- conversions between the translator's types
    /// A copy of the value a place holds: PHP's arrays and strings are values, and so are the
    /// translated objects (an interface's object is copied as its class's).
    Owned(Box<Expr>),
    /// A copy of the value a place holds, the plain way (an island's result).
    Cloned(Box<Expr>),
    /// An integer where PHP takes a float.
    Widen(Box<Expr>),
    /// A value into a nullable slot (not null).
    SomeOf(Box<Expr>),
    /// An object into a slot of one of its interfaces (the expression's type names it).
    Upcast(Box<Expr>),
    /// A typed value as PHP's untyped value. `read_only`: the slot only reads it, so a place
    /// already holding an untyped value needs no copy.
    ToValue {
        x: Box<Expr>,
        read_only: bool,
    },
    /// An untyped value into a slot of the expression's type: PHP's type check, strict
    /// (`declare(strict_types=1)`, a `TypeError` otherwise) or coercive.
    FromValue {
        x: Box<Expr>,
        strict: bool,
    },
    /// PHP's conversion to bool.
    Truthy(Box<Expr>),
    /// PHP's conversion to string.
    ToStr(Box<Expr>),
    /// An object passed to a parameter: by reference (PHP passes a handle). `mutable`: the
    /// callee may change it. `reborrow`: the expression already is a reference (a parameter,
    /// `$this` in a method).
    Ref {
        x: Box<Expr>,
        mutable: bool,
        reborrow: bool,
    },
    /// An interface's object built from an untyped value, passed by reference.
    DerefRef(Box<Expr>),
    /// A value passed to a `?Class` parameter (null, an object, or a nullable object); the
    /// expression's type is the parameter's.
    OptRef(Box<Expr>),
    /// An integer as PHP's untyped value (an operand of `/`, a list's position key).
    IntValue(Box<Expr>),

    // -- operators over values the translator typed
    /// `!$x` (the operand is a [`ExprKind::Truthy`]).
    Not(Box<Expr>),
    Logic {
        op: LogicOp,
        a: Box<Expr>,
        b: Box<Expr>,
    },
    FloatArith {
        op: ArithOp,
        a: Box<Expr>,
        b: Box<Expr>,
    },
    Cmp {
        op: CmpOp,
        a: Box<Expr>,
        b: Box<Expr>,
    },
    Bit {
        op: BitOp,
        a: Box<Expr>,
        b: Box<Expr>,
    },
    /// `-$x` of a float.
    FloatNeg(Box<Expr>),
    /// `~$x` of an integer.
    BitNot(Box<Expr>),
    /// A bool as an integer (`(int) true`), or a comparison's ordering (`<=>`).
    IntFrom(Box<Expr>),
    FloatMath {
        f: FloatFn,
        x: Box<Expr>,
    },
    /// `$x === null` of a nullable value.
    IsNone(Box<Expr>),
    /// `is_null($x)` of an untyped value.
    ValueIsNull(Box<Expr>),
    /// `$x instanceof Class` of an untyped value.
    IsInstance {
        value: Box<Expr>,
        class: ClassRef,
    },

    // -- the runtime
    /// A runtime function: PHP's built-in function or operator over PHP's values. `None`: an
    /// optional argument PHP's call leaves out (the function takes it as "not given", unlike a
    /// default).
    Rt {
        f: RtFn,
        args: Vec<Option<Expr>>,
    },
    /// An array literal: `(key, value)` in order, no key appends.
    ArrayLit(Vec<(Option<Expr>, Expr)>),
    /// A callback (`array_map`, `array_filter`): one parameter, one expression.
    Closure(Box<Closure>),

    // -- calls (a method of the app may throw)
    /// `new Class(..)`.
    New {
        class: ClassRef,
        args: Vec<Expr>,
    },
    /// `Class::method(..)` (also a static method called through an object).
    StaticCall {
        class: ClassRef,
        method: Member,
        args: Vec<Expr>,
    },
    /// `$object->method(..)`.
    MethodCall {
        object: Box<Expr>,
        method: Member,
        args: Vec<Expr>,
    },
    /// `$object?->method(..)` on an object that may be null: the call, or null; PHP evaluates
    /// the arguments only when there is an object. `ret`: the method's return type.
    NullsafeCall {
        object: Box<Expr>,
        method: Member,
        args: Vec<Expr>,
        ret: Ty,
    },
    /// `Enum::from($v)` (a `ValueError` for no case), `Enum::tryFrom($v)` (null).
    EnumFrom {
        class: ClassRef,
        value: Box<Expr>,
        try_from: bool,
    },

    // -- control inside expressions
    /// `$c ? $a : $b` (the condition a [`ExprKind::Truthy`]).
    Ternary {
        cond: Box<Expr>,
        then: Box<Expr>,
        otherwise: Box<Expr>,
    },
    /// `$a ?: $b` where reading `$a` twice isn't reading it once (a call, an operator): `value`
    /// (`$a`) is evaluated once and held; `cond` (its truthiness) and `then` (it in the result's
    /// type) read what is held as [`ExprKind::Bound`]; `otherwise` is `$b`.
    Elvis {
        value: Box<Expr>,
        cond: Box<Expr>,
        then: Box<Expr>,
        otherwise: Box<Expr>,
    },
    /// The value the innermost [`ExprKind::Elvis`] around it holds.
    Bound,
    Match(Box<Match>),
    /// `$a ?? $b`: `$b` is evaluated only when `$a` is missing or null.
    Coalesce {
        left: Box<OptRead>,
        default: Box<Expr>,
    },
    /// `isset($a, $b['k'])`.
    Isset(Vec<OptRead>),
    /// `empty($x)`.
    Empty(Box<OptRead>),
    /// `throw new X($message)` as an expression (its type is [`Ty::Never`]).
    Throw(Box<Throw>),
    /// `++$i`, `$i--` inside an expression: the assignment, then the new (`pre`) or the old
    /// value (`read`).
    IncDec {
        pre: bool,
        assign: Box<Stmt>,
        read: Box<Expr>,
    },
    /// `app($class)` with a class name computed at run time, into an interface slot.
    ContainerBuild(Box<ContainerBuild>),
    /// Laravel's `Arr::except($array, ['a', 'b'])` with literal keys without a dot.
    ArrExcept {
        array: Box<Expr>,
        keys: Vec<String>,
    },
    /// An expression the translator wrote for another class's code (a parameter's default,
    /// which PHP evaluates in the callee's class): its classes are named as `module`'s code
    /// names them.
    Scoped {
        module: String,
        x: Box<Expr>,
    },

    // -- not printed
    /// The value of a typing pass, whose output is thrown away; a printer never sees one.
    Hole,
}

/// A callback with one parameter whose body is one expression.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Closure {
    /// The parameter's PHP name.
    pub param: String,
    /// Its declared type: the untyped value the runtime passes is checked into it.
    pub param_ty: Ty,
    /// The file declares `strict_types`.
    pub strict: bool,
    /// The body, as an untyped value ([`ExprKind::ToValue`]) or a bool ([`ExprKind::Truthy`]).
    pub body: Expr,
}

/// `match ($subject) { a, b => x, default => y }`: arms compared with `===`.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Match {
    /// The subject, as an untyped value.
    pub subject: Expr,
    /// The arms: their conditions (untyped values), their result (in the match's type).
    pub arms: Vec<(Vec<Expr>, Expr)>,
    /// The `default` arm; without one, no match is PHP's `UnhandledMatchError`.
    pub default: Option<Expr>,
}

/// `app($class)` into an interface slot: the container builds the class the computed name
/// names, among the interface's concrete classes (PHP's class names are case-insensitive, a
/// leading `\` is allowed).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ContainerBuild {
    /// The class name, as a string.
    pub name: Expr,
    /// The classes the container builds, by lower-case name (none takes constructor arguments).
    pub arms: Vec<(String, ClassRef)>,
    /// The slot is nullable.
    pub nullable: bool,
    /// The app's other classes (lower-case): the container builds them, the return type check
    /// fails (`TypeError`).
    pub others: Vec<String>,
    /// That `TypeError`'s message, with `{}` for the class name.
    pub type_error: String,
}

/// A value that may be missing or null, for `??`, `isset()` and `empty()`.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub enum OptRead {
    /// `$base['key']`: missing when the key isn't there.
    Index { base: Box<OptBase>, key: Expr },
    /// Any other value, converted to an untyped value; `null_is_missing`: it may be null.
    Value { x: Expr, null_is_missing: bool },
}

/// The array an [`OptRead::Index`] reads from.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub enum OptBase {
    /// `$a['k']['j']`: the inner read (missing reads as an empty value).
    Nested(Box<OptRead>),
    /// An untyped value.
    Value(Box<Expr>),
}

/// `throw new Class($message)` of one of PHP's own exception classes.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Throw {
    pub class: String,
    /// The message (a string); none: PHP's empty message.
    pub message: Option<Expr>,
}

// ---------------------------------------------------------------------------------------------
// Runtime functions
// ---------------------------------------------------------------------------------------------

/// A function of the runtime of PHP's value semantics, by the stable name both runtimes use.
/// [`RtFn::throws`] says whether it can raise one of PHP's throwables.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum RtFn {
    // strings
    Strlen,
    Substr,
    Strtoupper,
    Strtolower,
    Ucfirst,
    Bin2hex,
    Base64Encode,
    Base64Decode,
    Trim,
    Rtrim,
    Ltrim,
    Strtr,
    StrReplace,
    StrContains,
    StrStartsWith,
    StrEndsWith,
    StrPad,
    StrRepeat,
    Implode,
    Explode,
    Sprintf,
    /// `number_format()` of a float.
    NumberFormat,
    /// `number_format()` of an int (PHP's exact integer path).
    NumberFormatLong,
    /// `number_format()` of an untyped value.
    NumberFormatValue,
    Hexdec,
    Dechex,
    Hash,
    HashHmac,
    HashEquals,
    JsonEncode,
    /// `json_decode($json, true)`.
    JsonDecodeAssoc,
    /// String concatenation of any number of strings (`.`, interpolation).
    Concat,
    IntToStr,
    FloatToStr,
    BoolToStr,
    /// PHP's string conversion of an untyped value.
    ToStr,
    // arrays
    Count,
    ArrayRand,
    ArrayValues,
    ArrayKeys,
    ArraySum,
    ArrayFlip,
    ArrayDiffKey,
    ArrayFill,
    InArray,
    ArrayKeyExists,
    ArrayIsList,
    ArrayMerge,
    ArrayMap,
    ArrayFilter,
    /// `array_filter($a)` without a callback.
    ArrayFilterTruthy,
    IsArray,
    IsInt,
    IsString,
    IsNumeric,
    /// `$a[$k]` (missing key: PHP's warning, an `ErrorException` under Laravel).
    Get,
    /// `(array) $x`.
    ToArray,
    // numbers and comparisons
    /// `+` of two ints. An overflow is Cognate's 501: the typed slot can't hold PHP's float.
    IntAdd,
    IntSub,
    IntMul,
    IntMod,
    Intdiv,
    /// `+` of untyped values.
    Add,
    Sub,
    Mul,
    Div,
    /// `/` of two floats.
    Fdiv,
    /// `%` of untyped values.
    Modulo,
    Pow,
    /// `-$x` of an untyped value.
    Neg,
    Shl,
    Shr,
    /// `round()` of a float.
    Round,
    /// `round()` of an untyped value.
    RoundValue,
    /// `abs()` of an untyped value.
    Abs,
    Min,
    Max,
    /// `(int)` of a float.
    FloatToInt,
    /// `(int)` of an untyped value.
    ToInt,
    /// `(float)` of an untyped value.
    ToFloat,
    /// `<=>`.
    Compare,
    Lt,
    Le,
    Gt,
    Ge,
    /// `===`.
    Identical,
    /// `==`.
    LooseEq,
    // random numbers, time, configuration
    MtSrand,
    MtRand,
    /// `mt_rand($min, $max)`.
    MtRandRange,
    MtGetrandmax,
    RandomInt,
    RandomBytes,
    Time,
    /// `Carbon::now()->getTimestamp()`.
    NowTimestamp,
    /// `config($key, $default)`.
    Config,
}

impl RtFn {
    /// The runtime's name of the function.
    pub fn name(self) -> &'static str {
        match self {
            Self::Strlen => "strlen",
            Self::Substr => "substr",
            Self::Strtoupper => "strtoupper",
            Self::Strtolower => "strtolower",
            Self::Ucfirst => "ucfirst",
            Self::Bin2hex => "bin2hex",
            Self::Base64Encode => "base64_encode",
            Self::Base64Decode => "base64_decode",
            Self::Trim => "trim",
            Self::Rtrim => "rtrim",
            Self::Ltrim => "ltrim",
            Self::Strtr => "strtr",
            Self::StrReplace => "str_replace",
            Self::StrContains => "str_contains",
            Self::StrStartsWith => "str_starts_with",
            Self::StrEndsWith => "str_ends_with",
            Self::StrPad => "str_pad",
            Self::StrRepeat => "str_repeat",
            Self::Implode => "implode",
            Self::Explode => "explode",
            Self::Sprintf => "sprintf",
            Self::NumberFormat => "number_format",
            Self::NumberFormatLong => "number_format_long",
            Self::NumberFormatValue => "number_format_value",
            Self::Hexdec => "hexdec",
            Self::Dechex => "dechex",
            Self::Hash => "hash",
            Self::HashHmac => "hash_hmac",
            Self::HashEquals => "hash_equals",
            Self::JsonEncode => "json_encode",
            Self::JsonDecodeAssoc => "json_decode_assoc",
            Self::Concat => "concat",
            Self::IntToStr => "int_to_str",
            Self::FloatToStr => "float_to_str",
            Self::BoolToStr => "bool_to_str",
            Self::ToStr => "to_str",
            Self::Count => "count",
            Self::ArrayRand => "array_rand",
            Self::ArrayValues => "array_values",
            Self::ArrayKeys => "array_keys",
            Self::ArraySum => "array_sum",
            Self::ArrayFlip => "array_flip",
            Self::ArrayDiffKey => "array_diff_key",
            Self::ArrayFill => "array_fill",
            Self::InArray => "in_array",
            Self::ArrayKeyExists => "array_key_exists",
            Self::ArrayIsList => "array_is_list",
            Self::ArrayMerge => "array_merge",
            Self::ArrayMap => "array_map",
            Self::ArrayFilter => "array_filter",
            Self::ArrayFilterTruthy => "array_filter_truthy",
            Self::IsArray => "is_array",
            Self::IsInt => "is_int",
            Self::IsString => "is_string",
            Self::IsNumeric => "is_numeric",
            Self::Get => "get",
            Self::ToArray => "to_array",
            Self::IntAdd => "int_add",
            Self::IntSub => "int_sub",
            Self::IntMul => "int_mul",
            Self::IntMod => "int_mod",
            Self::Intdiv => "intdiv",
            Self::Add => "add",
            Self::Sub => "sub",
            Self::Mul => "mul",
            Self::Div => "div",
            Self::Fdiv => "fdiv",
            Self::Modulo => "modulo",
            Self::Pow => "pow",
            Self::Neg => "neg",
            Self::Shl => "shl",
            Self::Shr => "shr",
            Self::Round => "round",
            Self::RoundValue => "round_value",
            Self::Abs => "abs",
            Self::Min => "min",
            Self::Max => "max",
            Self::FloatToInt => "float_to_int",
            Self::ToInt => "to_int",
            Self::ToFloat => "to_float",
            Self::Compare => "compare",
            Self::Lt => "lt",
            Self::Le => "le",
            Self::Gt => "gt",
            Self::Ge => "ge",
            Self::Identical => "identical",
            Self::LooseEq => "loose_eq",
            Self::MtSrand => "mt_srand",
            Self::MtRand => "mt_rand",
            Self::MtRandRange => "mt_rand_range",
            Self::MtGetrandmax => "mt_getrandmax",
            Self::RandomInt => "random_int",
            Self::RandomBytes => "random_bytes",
            Self::Time => "time",
            Self::NowTimestamp => "now_timestamp",
            Self::Config => "config",
        }
    }

    /// Whether the function can raise one of PHP's throwables (a `TypeError`, a
    /// `DivisionByZeroError`, an `ErrorException` for a missing key, ...): the caller propagates
    /// it.
    pub fn throws(self) -> bool {
        matches!(
            self,
            Self::StrPad
                | Self::StrRepeat
                | Self::Implode
                | Self::Explode
                | Self::Sprintf
                | Self::Hexdec
                | Self::Trim
                | Self::Rtrim
                | Self::Ltrim
                | Self::NumberFormat
                | Self::NumberFormatLong
                | Self::NumberFormatValue
                | Self::Round
                | Self::Hash
                | Self::HashHmac
                | Self::JsonEncode
                | Self::ToStr
                | Self::FloatToStr
                | Self::ToInt
                | Self::FloatToInt
                | Self::ToArray
                | Self::Count
                | Self::ArrayRand
                | Self::ArrayValues
                | Self::ArrayKeys
                | Self::ArraySum
                | Self::ArrayFlip
                | Self::ArrayDiffKey
                | Self::ArrayFill
                | Self::InArray
                | Self::ArrayKeyExists
                | Self::ArrayIsList
                | Self::ArrayMerge
                | Self::ArrayMap
                | Self::ArrayFilter
                | Self::ArrayFilterTruthy
                | Self::Get
                | Self::IntAdd
                | Self::IntSub
                | Self::IntMul
                | Self::IntMod
                | Self::Intdiv
                | Self::Add
                | Self::Sub
                | Self::Mul
                | Self::Div
                | Self::Fdiv
                | Self::Modulo
                | Self::Pow
                | Self::Neg
                | Self::Shl
                | Self::Shr
                | Self::RoundValue
                | Self::Abs
                | Self::Min
                | Self::Max
                | Self::MtRandRange
                | Self::RandomInt
                | Self::RandomBytes
                | Self::Config
        )
    }
}

// ---------------------------------------------------------------------------------------------
// Statements and bodies
// ---------------------------------------------------------------------------------------------

/// Where an element write goes: a variable or `$this->property`.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub enum Place {
    Var(String),
    Prop(Member),
}

/// A `foreach` variable.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub enum LoopVar {
    /// No key variable.
    Discard,
    /// A variable the loop introduces.
    Bind(String),
    /// A variable declared before the loop: the loop writes it, and it keeps the last value
    /// after the loop, as in PHP.
    Existing(String),
}

/// One element of `[$a, 'k' => $b] = $value`.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ListItem {
    /// The key it reads (an untyped value); none: its position.
    pub key: Option<Expr>,
    pub target: ListTarget,
}

/// Where a list element goes.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub enum ListTarget {
    /// An array element (`[$a['x']] = ..`).
    Path {
        place: Place,
        keys: Vec<Option<Expr>>,
    },
    /// A variable of type `ty`, the value checked into it; `declare`: its first assignment.
    Var {
        var: String,
        ty: Ty,
        strict: bool,
        declare: bool,
    },
}

/// A statement.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub enum Stmt {
    /// A variable's first assignment; `mutable`: a later statement changes it.
    Let {
        var: String,
        mutable: bool,
        value: Expr,
    },
    /// A later assignment of a variable.
    Assign {
        var: String,
        value: Expr,
    },
    /// `$this->property = $value`.
    SetProp {
        field: Member,
        value: Expr,
    },
    /// `$place[$k1][] = $value` (no key: append); the keys and the value are untyped values.
    SetPath {
        place: Place,
        keys: Vec<Option<Expr>>,
        value: Expr,
    },
    /// `[$a, 'k' => $b] = $value` (the value untyped).
    List {
        value: Expr,
        items: Vec<ListItem>,
    },
    /// `unset($place[$key])`.
    Unset {
        place: Place,
        key: Expr,
    },
    /// `if` / `elseif` / `else` (the conditions are [`ExprKind::Truthy`]).
    If {
        branches: Vec<(Expr, Vec<Stmt>)>,
        otherwise: Option<Vec<Stmt>>,
    },
    /// `foreach ($subject as $key => $value)` over an untyped value.
    Foreach {
        subject: Expr,
        key: LoopVar,
        value: LoopVar,
        body: Vec<Stmt>,
    },
    /// `while` (a `for` without `continue` too).
    While {
        cond: Expr,
        body: Vec<Stmt>,
    },
    /// `break` and `continue` of the innermost loop.
    Break,
    Continue,
    /// `return` (none: `return;`).
    Return(Option<Expr>),
    Throw(Throw),
    /// An expression for its effect.
    Expr(Expr),
}

/// A function's body: the variables declared at its top (first assigned inside a nested block,
/// or read before their first assignment), its statements, and, when PHP can fall off its end,
/// what falling off does.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Block {
    pub hoisted: Vec<(String, Ty)>,
    pub stmts: Vec<Stmt>,
    pub fall_off: Option<FallOff>,
}

/// What falling off the end of a body does in PHP (probed on PHP 8.4: every declared return
/// type but `void`, `?int` and `mixed` included, throws).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub enum FallOff {
    /// Nothing is returned: a `void` method, or code that returns no value.
    Nothing,
    /// Null, in the method's return type: a method without a declared return type.
    Null(Ty),
    /// A declared return type rejects the missing value: PHP throws a `TypeError` with this
    /// message (`C::m(): Return value must be of type int, none returned`, the class being the
    /// one that declares the method).
    TypeError(String),
    /// A method declared `never` returned: the `TypeError` that names the method (`C::m`), in the
    /// words of the app's PHP versions.
    Never(String),
}

// ---------------------------------------------------------------------------------------------
// Walking the tree
// ---------------------------------------------------------------------------------------------

impl Expr {
    /// Calls `stmt` on every statement and `expr` on every expression directly inside this one
    /// (not deeper: the callbacks recurse themselves).
    pub fn for_each_child_mut(
        &mut self,
        stmt: &mut dyn FnMut(&mut Stmt),
        expr: &mut dyn FnMut(&mut Expr),
    ) {
        match &mut self.kind {
            ExprKind::Str(_)
            | ExprKind::Int(_)
            | ExprKind::Float(_)
            | ExprKind::Bool(_)
            | ExprKind::Null
            | ExprKind::RawInt(_)
            | ExprKind::Const(_)
            | ExprKind::Var(_)
            | ExprKind::This
            | ExprKind::EnumCase { .. }
            | ExprKind::ClassConst { .. }
            | ExprKind::Bound
            | ExprKind::Hole => {}
            ExprKind::Prop { object: x, .. }
            | ExprKind::NonNull(x)
            | ExprKind::EnumValue(x)
            | ExprKind::Owned(x)
            | ExprKind::Cloned(x)
            | ExprKind::Widen(x)
            | ExprKind::SomeOf(x)
            | ExprKind::Upcast(x)
            | ExprKind::ToValue { x, .. }
            | ExprKind::FromValue { x, .. }
            | ExprKind::Truthy(x)
            | ExprKind::ToStr(x)
            | ExprKind::Ref { x, .. }
            | ExprKind::DerefRef(x)
            | ExprKind::OptRef(x)
            | ExprKind::IntValue(x)
            | ExprKind::Not(x)
            | ExprKind::FloatNeg(x)
            | ExprKind::BitNot(x)
            | ExprKind::IntFrom(x)
            | ExprKind::FloatMath { x, .. }
            | ExprKind::IsNone(x)
            | ExprKind::ValueIsNull(x)
            | ExprKind::IsInstance { value: x, .. }
            | ExprKind::EnumFrom { value: x, .. }
            | ExprKind::ArrExcept { array: x, .. }
            | ExprKind::Scoped { x, .. } => expr(x),
            ExprKind::Logic { a, b, .. }
            | ExprKind::FloatArith { a, b, .. }
            | ExprKind::Cmp { a, b, .. }
            | ExprKind::Bit { a, b, .. } => {
                expr(a);
                expr(b);
            }
            ExprKind::Rt { args, .. } => {
                for a in args.iter_mut().flatten() {
                    expr(a);
                }
            }
            ExprKind::ArrayLit(items) => {
                for (k, v) in items {
                    if let Some(k) = k {
                        expr(k);
                    }
                    expr(v);
                }
            }
            ExprKind::Closure(c) => expr(&mut c.body),
            ExprKind::New { args, .. } | ExprKind::StaticCall { args, .. } => {
                for a in args {
                    expr(a);
                }
            }
            ExprKind::MethodCall { object, args, .. }
            | ExprKind::NullsafeCall { object, args, .. } => {
                expr(object);
                for a in args {
                    expr(a);
                }
            }
            ExprKind::Ternary {
                cond,
                then,
                otherwise,
            } => {
                expr(cond);
                expr(then);
                expr(otherwise);
            }
            ExprKind::Elvis {
                value,
                cond,
                then,
                otherwise,
            } => {
                expr(value);
                expr(cond);
                expr(then);
                expr(otherwise);
            }
            ExprKind::Match(m) => {
                expr(&mut m.subject);
                for (conds, value) in &mut m.arms {
                    for c in conds {
                        expr(c);
                    }
                    expr(value);
                }
                if let Some(d) = &mut m.default {
                    expr(d);
                }
            }
            ExprKind::Coalesce { left, default } => {
                left.for_each_expr_mut(expr);
                expr(default);
            }
            ExprKind::Isset(items) => {
                for o in items {
                    o.for_each_expr_mut(expr);
                }
            }
            ExprKind::Empty(o) => o.for_each_expr_mut(expr),
            ExprKind::Throw(t) => {
                if let Some(m) = &mut t.message {
                    expr(m);
                }
            }
            ExprKind::IncDec { assign, read, .. } => {
                stmt(assign);
                expr(read);
            }
            ExprKind::ContainerBuild(c) => expr(&mut c.name),
        }
    }
}

impl Expr {
    /// Whether the expression reads or writes `place` (the variable, or `$this`'s property)
    /// anywhere inside it, closures and nested statements included.
    pub fn touches(&self, place: &Place) -> bool {
        let found = std::cell::Cell::new(false);
        let mut copy = self.clone();
        expr_touches(&mut copy, place, &found);
        found.get()
    }
}

fn expr_touches(e: &mut Expr, place: &Place, found: &std::cell::Cell<bool>) {
    if found.get() {
        return;
    }
    let hit = match (&e.kind, place) {
        (ExprKind::Var(n), Place::Var(p)) => n == p,
        (ExprKind::Prop { object, field }, Place::Prop(m)) => {
            matches!(object.kind, ExprKind::This) && field.php == m.php
        }
        _ => false,
    };
    if hit {
        found.set(true);
        return;
    }
    e.for_each_child_mut(&mut |s| stmt_touches(s, place, found), &mut |x| {
        expr_touches(x, place, found)
    });
}

fn stmt_touches(s: &mut Stmt, place: &Place, found: &std::cell::Cell<bool>) {
    if found.get() {
        return;
    }
    let hit = match (&*s, place) {
        (Stmt::Let { var, .. } | Stmt::Assign { var, .. }, Place::Var(p)) => var == p,
        (Stmt::SetProp { field, .. }, Place::Prop(m)) => field.php == m.php,
        (Stmt::SetPath { place: q, .. } | Stmt::Unset { place: q, .. }, p) => q == p,
        _ => false,
    };
    if hit {
        found.set(true);
        return;
    }
    s.for_each_child_mut(&mut |s| stmt_touches(s, place, found), &mut |x| {
        expr_touches(x, place, found)
    });
}

/// The name [`member_key`] gives a class's constructor (PHP's own).
pub const CONSTRUCTOR: &str = "__construct";
/// The name [`member_key`] gives a container singleton as the providers fill it ([`Booted`]).
pub const BOOTED: &str = "cognate_booted";

/// A member of one of the app's services classes as one name: `Class::method`, the method
/// lower-case (PHP's method names ignore case), [`CONSTRUCTOR`] or [`BOOTED`].
pub fn member_key(class: &str, member: &str) -> String {
    format!("{class}::{}", member.to_ascii_lowercase())
}

/// The members of the app's classes a tree runs, by [`member_key`], each once, in the tree's
/// order: the methods it calls, by the class the translator gave the receiver, and the
/// constructors (`new`, and the classes the container may build). A receiver without a class of
/// the app's gives a name no class has.
#[derive(Default)]
struct Callees(Vec<String>);

impl Callees {
    fn add(&mut self, class: Option<&ClassRef>, member: &str) {
        let key = member_key(class.map_or("?", |c| &c.fqn), member);
        if !self.0.contains(&key) {
            self.0.push(key);
        }
    }

    fn expr(found: &std::cell::RefCell<Self>, e: &mut Expr) {
        match &e.kind {
            ExprKind::New { class, .. } => found.borrow_mut().add(Some(class), CONSTRUCTOR),
            ExprKind::StaticCall { class, method, .. } => {
                found.borrow_mut().add(Some(class), &method.php);
            }
            ExprKind::MethodCall { object, method, .. }
            | ExprKind::NullsafeCall { object, method, .. } => {
                found.borrow_mut().add(object.ty.class(), &method.php);
            }
            ExprKind::ContainerBuild(c) => {
                for (_, class) in &c.arms {
                    found.borrow_mut().add(Some(class), CONSTRUCTOR);
                }
            }
            _ => {}
        }
        e.for_each_child_mut(&mut |s| Self::stmt(found, s), &mut |x| Self::expr(found, x));
    }

    fn stmt(found: &std::cell::RefCell<Self>, s: &mut Stmt) {
        s.for_each_child_mut(&mut |s| Self::stmt(found, s), &mut |x| Self::expr(found, x));
    }

    /// Those of `exprs`, then of `stmts`.
    fn of<'a>(exprs: impl IntoIterator<Item = &'a Expr>, stmts: &[Stmt]) -> Vec<String> {
        let found = std::cell::RefCell::new(Self::default());
        for e in exprs {
            Self::expr(&found, &mut e.clone());
        }
        for s in stmts {
            Self::stmt(&found, &mut s.clone());
        }
        found.into_inner().0
    }
}

impl Ty {
    /// The app's class an object of this type (or a nullable one) has.
    pub(crate) fn class(&self) -> Option<&ClassRef> {
        match self {
            Ty::Obj(c) => Some(c),
            Ty::Opt(t) => t.class(),
            _ => None,
        }
    }
}

impl Expr {
    /// The members of the app's classes the expression runs ([`member_key`]).
    pub fn callees(&self) -> Vec<String> {
        Callees::of([self], &[])
    }
}

impl Expr {
    /// Whether `test` holds for the expression and every one inside it, closures and nested
    /// statements included.
    pub fn every(&self, test: &dyn Fn(&ExprKind) -> bool) -> bool {
        fn stmt(s: &mut Stmt, ok: &std::cell::Cell<bool>, test: &dyn Fn(&ExprKind) -> bool) {
            s.for_each_child_mut(&mut |s| stmt(s, ok, test), &mut |x| expr(x, ok, test));
        }
        fn expr(e: &mut Expr, ok: &std::cell::Cell<bool>, test: &dyn Fn(&ExprKind) -> bool) {
            ok.set(ok.get() && test(&e.kind));
            e.for_each_child_mut(&mut |s| stmt(s, ok, test), &mut |x| expr(x, ok, test));
        }
        let ok = std::cell::Cell::new(true);
        expr(&mut self.clone(), &ok, test);
        ok.get()
    }
}

impl Block {
    /// The members of the app's classes the statements run ([`member_key`]).
    pub fn callees(&self) -> Vec<String> {
        Callees::of([], &self.stmts)
    }
}

impl ClassItem {
    /// Each translated member of the class with what it runs, all by [`member_key`].
    pub fn callees(&self) -> Vec<(String, Vec<String>)> {
        let mut out = Vec::new();
        let methods = match &self.body {
            ClassBody::Struct(s) => {
                if let CtorBody::Translated { fields, block, .. } = &s.ctor.body {
                    let defaults = fields.iter().filter_map(|(_, init)| match init {
                        FieldInit::Expr(e) => Some(e),
                        _ => None,
                    });
                    out.push((
                        member_key(&self.class.fqn, CONSTRUCTOR),
                        Callees::of(defaults, &block.stmts),
                    ));
                }
                &s.methods[..]
            }
            ClassBody::Enum(e) => &e.methods[..],
            // An interface's methods have no body: its classes' do.
            ClassBody::Trait(_) => &[],
        };
        for m in methods {
            if let MethodBody::Translated { block, .. } = &m.body {
                out.push((member_key(&self.class.fqn, &m.member.php), block.callees()));
            }
        }
        out
    }
}

impl Booted {
    /// The members of the app's classes the singleton's making runs ([`member_key`]).
    pub fn callees(&self) -> Vec<String> {
        Callees::of(std::iter::once(&self.new).chain(&self.calls), &[])
    }
}

impl OptRead {
    /// Calls `expr` on every expression directly inside the read.
    pub fn for_each_expr_mut(&mut self, expr: &mut dyn FnMut(&mut Expr)) {
        match self {
            OptRead::Index { base, key } => {
                match &mut **base {
                    OptBase::Nested(inner) => inner.for_each_expr_mut(expr),
                    OptBase::Value(e) => expr(e),
                }
                expr(key);
            }
            OptRead::Value { x, .. } => expr(x),
        }
    }
}

impl Stmt {
    /// Calls `stmt` on every statement and `expr` on every expression directly inside this one
    /// (not deeper: the callbacks recurse themselves).
    pub fn for_each_child_mut(
        &mut self,
        stmt: &mut dyn FnMut(&mut Stmt),
        expr: &mut dyn FnMut(&mut Expr),
    ) {
        match self {
            Stmt::Let { value, .. }
            | Stmt::Assign { value, .. }
            | Stmt::SetProp { value, .. }
            | Stmt::Return(Some(value))
            | Stmt::Expr(value) => expr(value),
            Stmt::SetPath { keys, value, .. } => {
                for k in keys.iter_mut().flatten() {
                    expr(k);
                }
                expr(value);
            }
            Stmt::List { value, items } => {
                expr(value);
                for item in items {
                    if let Some(k) = &mut item.key {
                        expr(k);
                    }
                    if let ListTarget::Path { keys, .. } = &mut item.target {
                        for k in keys.iter_mut().flatten() {
                            expr(k);
                        }
                    }
                }
            }
            Stmt::Unset { key, .. } => expr(key),
            Stmt::If {
                branches,
                otherwise,
            } => {
                for (cond, body) in branches {
                    expr(cond);
                    for s in body {
                        stmt(s);
                    }
                }
                for s in otherwise.iter_mut().flatten() {
                    stmt(s);
                }
            }
            Stmt::Foreach { subject, body, .. } => {
                expr(subject);
                for s in body {
                    stmt(s);
                }
            }
            Stmt::While { cond, body } => {
                expr(cond);
                for s in body {
                    stmt(s);
                }
            }
            Stmt::Throw(t) => {
                if let Some(m) = &mut t.message {
                    expr(m);
                }
            }
            Stmt::Break | Stmt::Continue | Stmt::Return(None) => {}
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Classes
// ---------------------------------------------------------------------------------------------

/// One of the app's classes, interfaces or enums.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ClassItem {
    pub class: ClassRef,
    /// Where PHP declares it.
    pub file: String,
    pub line: u32,
    /// Its PHP docblock.
    pub doc: Option<String>,
    /// The file declares `strict_types`.
    pub strict: bool,
    pub body: ClassBody,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub enum ClassBody {
    Struct(Box<StructItem>),
    Trait(TraitItem),
    Enum(EnumItem),
}

/// A class: its properties, constants, constructor and methods.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct StructItem {
    /// In PHP's property order.
    pub fields: Vec<Field>,
    pub consts: Vec<ConstItem>,
    pub ctor: Constructor,
    /// The methods but the constructor, ordered by lower-case name.
    pub methods: Vec<Method>,
    /// The app's interfaces it implements.
    pub impls: Vec<TraitImpl>,
    /// How the equivalence driver calls the constructor; none: it can't.
    pub api_construct: Option<Vec<ApiParam>>,
}

/// A property.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Field {
    pub member: Member,
    pub ty: Ty,
    pub public: bool,
}

/// A class constant.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ConstItem {
    /// The PHP name (also the identifier).
    pub name: String,
    pub public: bool,
    pub value: ConstValue,
}

/// A class constant's value.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub enum ConstValue {
    /// A scalar literal; `neg`: PHP writes it negated (`-1`, `-0.5`).
    Scalar { lit: ScalarLit, neg: bool },
    /// Any other value (an array), computed when it is read.
    Array(Box<Expr>),
}

/// A scalar literal of a constant or an enum case.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub enum ScalarLit {
    Int(i64),
    Float(f64),
    Bool(bool),
    Str(String),
}

/// An interface: its methods' signatures, and the concrete classes that implement it (an
/// untyped value converts into one of them).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TraitItem {
    pub methods: Vec<(Member, Signature)>,
    pub implementors: Vec<ClassRef>,
}

/// An enum: its cases (with their backing values) and methods.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct EnumItem {
    pub cases: Vec<(String, Option<ScalarLit>)>,
    /// `int` or `string`; none: a pure enum.
    pub backing: Option<Backing>,
    /// Ordered by lower-case name.
    pub methods: Vec<Method>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum Backing {
    Int,
    Str,
}

/// How a method receives its object.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum Receiver {
    /// A static method.
    Static,
    /// The object, unchanged.
    Ref,
    /// The object, which the method changes.
    Mut,
}

/// A method's parameters and return type.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Signature {
    pub receiver: Receiver,
    pub params: Vec<Param>,
    pub ret: Ty,
}

/// A parameter.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Param {
    /// Its PHP name.
    pub var: String,
    pub ty: Ty,
    /// The body assigns to it.
    pub reassigned: bool,
}

/// A method of a class or an enum.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Method {
    pub member: Member,
    pub public: bool,
    /// Where its body is (an inherited method's: its declaring class's file).
    pub file: String,
    pub line: u32,
    pub doc: Option<String>,
    pub sig: Signature,
    pub body: MethodBody,
    /// How the equivalence driver calls it (public methods): `Some(None)` when it can't.
    pub api: Option<Option<Vec<ApiParam>>>,
}

/// What a method does.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub enum MethodBody {
    /// Translated. `hoisted`: variables are declared at its top (assigned before read on some
    /// path). `unused`: parameters the body never reads.
    Translated {
        hoisted: bool,
        unused: Vec<String>,
        block: Block,
    },
    /// Not translated: it fails with `Cognate\NotTranslated`; the gaps say why.
    NotTranslated { gaps: Vec<Gap> },
    /// An abstract method of an abstract class: PHP never calls it.
    Abstract,
}

/// A class's constructor (`new Class(..)`; a class without one has none of PHP's).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Constructor {
    /// The PHP constructor's line, when the class has one.
    pub decl_line: Option<u32>,
    pub sig: Signature,
    /// Variables are declared at the top of its body.
    pub hoisted: bool,
    pub body: CtorBody,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub enum CtorBody {
    /// The fields' initial values (promoted parameters, defaults), then the body on the new
    /// object; `this_mut`: the body changes it.
    Translated {
        fields: Vec<(Member, FieldInit)>,
        this_mut: bool,
        block: Block,
    },
    NotTranslated {
        gaps: Vec<Gap>,
    },
}

/// A field's initial value.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub enum FieldInit {
    /// A promoted constructor parameter (an object's is copied).
    Param { var: String, ty: Ty },
    /// The property's default.
    Expr(Expr),
    /// The type's zero: the constructor assigns it before any read.
    Zero(Ty),
    /// An untyped property: null.
    Null,
    /// A nullable property: null.
    NoneOpt,
    /// A promoted property whose parameter isn't there.
    Default,
}

/// An interface's methods, implemented by a class's.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TraitImpl {
    pub iface: ClassRef,
    pub methods: Vec<ImplMethod>,
}

/// One method of a [`TraitImpl`]: the interface's method and signature, the class's method that
/// implements it, and the arguments the impl passes it: the parameters the interface's
/// signature declares (an implementation may name its own parameters differently).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ImplMethod {
    pub iface_method: Member,
    pub sig: Signature,
    pub method: Member,
    pub args: Vec<String>,
}

/// A parameter as the equivalence driver passes it: the case's argument at `index` (an untyped
/// value), checked into the parameter's type; a left-out one takes `default`.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ApiParam {
    pub index: usize,
    pub ty: Ty,
    pub default: Option<Expr>,
}

/// A container singleton the app's service providers fill: a new object, then every call they
/// make on it, in PHP's order.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Booted {
    pub class: ClassRef,
    /// Each call's provider, file, line and method.
    pub docs: Vec<(String, String, u32, String)>,
    pub new: Expr,
    pub calls: Vec<Expr>,
}

/// A parameter's PHP default, as the catalog hands it to the handler rules.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub enum DefaultLit {
    Int(i64),
    Float(f64),
    Bool(bool),
    Null,
    Str(String),
    /// `[]`.
    EmptyArray,
}
