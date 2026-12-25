package apptests

import (
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"testing"
)

// A test of the generated phprt package that reads the answers PHP gave.
const versionsProgram = `package phprt

import (
	"encoding/hex"
	"encoding/json"
	"errors"
	"fmt"
	"math"
	"os"
	"slices"
	"strconv"
	"strings"
	"testing"
	"unicode/utf8"

	"app/php"
)

type fixtureObject struct{ class, name string }

func (o fixtureObject) ClassName() string    { return o.class }
func (o fixtureObject) PublicProps() *Array  { return NewArray() }
func (o fixtureObject) CloneValue() Value    { return o }

type fixtureCase struct{ fixtureObject }

func (o fixtureCase) CaseName() string  { return o.name }
func (o fixtureCase) CloneValue() Value { return o }

func readFixture(text string) Value {
	switch text {
	case "null":
		return nil
	case "true":
		return true
	case "false":
		return false
	case "a[]":
		return NewArray()
	case "a[i:0=>i:1]":
		return List(int64(1))
	case "f:NAN":
		return math.NaN()
	}
	kind, rest, _ := strings.Cut(text, ":")
	switch kind {
	case "s":
		return rest
	case "x":
		b, err := hex.DecodeString(rest)
		if err != nil {
			panic(err)
		}
		return string(b)
	case "i":
		n, err := strconv.ParseInt(rest, 10, 64)
		if err != nil {
			panic(err)
		}
		return n
	case "f":
		n, err := strconv.ParseUint(rest, 16, 64)
		if err != nil {
			panic(err)
		}
		return math.Float64frombits(n)
	case "o":
		return fixtureObject{class: rest}
	case "e":
		class, name, _ := strings.Cut(rest, "::")
		return fixtureCase{fixtureObject{class, name}}
	}
	panic(text)
}

func showFixture(v Value) string {
	switch v := v.(type) {
	case nil:
		return "null"
	case bool:
		return strconv.FormatBool(v)
	case int64:
		return "i:" + strconv.FormatInt(v, 10)
	case float64:
		if math.IsNaN(v) {
			return "f:NAN"
		}
		return fmt.Sprintf("f:%016x", math.Float64bits(v))
	case string:
		control := strings.ContainsFunc(v, func(r rune) bool { return r < ' ' || r == 0x7f })
		if control || !utf8.ValidString(v) {
			return "x:" + hex.EncodeToString([]byte(v))
		}
		return "s:" + v
	case *Array:
		var items []string
		for _, e := range v.Entries() {
			items = append(items, showFixture(e.Key)+"=>"+showFixture(e.Value))
		}
		return "a[" + strings.Join(items, ", ") + "]"
	}
	return fmt.Sprintf("%#v", v)
}

func callFixture(op string, args []Value) Value {
	a := args[0]
	var list *string
	if len(args) > 1 {
		if s, ok := args[1].(string); ok {
			list = &s
		}
	}
	switch op {
	case "match":
		panic(UnhandledMatch(a))
	case "never":
		panic(NeverReturned(a.(string)))
	case "int":
		return ToInt(a)
	case "string":
		return ToStr(a)
	case "bool":
		return ToBool(a)
	case "array":
		return ToArray(a)
	case "key":
		return NewArray().With(KeyOf(a), int64(1))
	case "trim":
		return Trim(a.(string), list)
	case "rtrim":
		return Rtrim(a.(string), list)
	case "ltrim":
		return Ltrim(a.(string), list)
	case "explode":
		return Explode(a.(string), *list, nil)
	case "str_pad":
		kind := int64(1)
		if len(args) > 3 {
			kind = args[3].(int64)
		}
		return StrPad(a.(string), args[1].(int64), args[2].(string), kind)
	case "password_get_info":
		if _, cost, ok := php.PasswordInfo(a.(string)); ok {
			return NewArray().Put("algo", "2y").Put("algoName", "bcrypt").Put("options", NewArray().Put("cost", cost))
		}
		return NewArray().Put("algo", nil).Put("algoName", "unknown").Put("options", NewArray())
	case "password_needs_rehash":
		// Not in the runtime: what the cost it reads gives.
		_, cost, ok := php.PasswordInfo(a.(string))
		return !ok || cost != args[1].(int64)
	case "sprintf":
		return Sprintf(a.(string), args[1:]...)
	case "hexdec":
		return Hexdec(a.(string))
	case "mod":
		return Modulo(a, args[1])
	case "<=>":
		return int64(Compare(a, args[1]))
	case "==":
		return LooseEq(a, args[1])
	}
	panic(op + " isn't run")
}

func answerFixture(op string, args []Value, versions ...int) string {
	php.Versions = versions
	v, err := Catch(func() Value { return callFixture(op, args) })
	if err != nil {
		var e *php.Exception
		if !errors.As(err, &e) {
			panic(err)
		}
		return "!" + e.Classes[0] + ": " + e.Message
	}
	return showFixture(v)
}

func TestVersionAnswers(t *testing.T) {
	text, err := os.ReadFile(os.Getenv("PHP_ANSWERS"))
	if err != nil {
		t.Fatal(err)
	}
	var fixture struct {
		Cases []struct {
			Op      string
			Args    []string
			Answers any
		}
	}
	if err := json.Unmarshal(text, &fixture); err != nil {
		t.Fatal(err)
	}
	four := []int{83, 84, 85, 86}
	rows, stopped := 0, 0
	for _, c := range fixture.Cases {
		// The Go target doesn't translate it.
		if c.Op == "array_rand" {
			continue
		}
		rows++
		args := make([]Value, len(c.Args))
		for i, a := range c.Args {
			args[i] = readFixture(a)
		}
		want := make([]string, len(four))
		for i := range want {
			switch answers := c.Answers.(type) {
			case string:
				want[i] = answers
			case []any:
				want[i] = answers[i].(string)
			}
		}
		for i, version := range four {
			if got := answerFixture(c.Op, args, version); got != want[i] {
				t.Errorf("%d %s %v: %s, PHP %s", version, c.Op, c.Args, got, want[i])
			}
		}
		all := answerFixture(c.Op, args, four...)
		if len(slices.Compact(slices.Clone(want))) == 1 {
			if all != want[0] {
				t.Errorf("all %s %v: %s, PHP %s", c.Op, c.Args, all, want[0])
			}
			continue
		}
		stopped++
		if !strings.HasPrefix(all, "!"+php.NotTranslatedClass+": ") {
			t.Errorf("all %s %v: %s, want the 501", c.Op, c.Args, all)
		}
	}
	fmt.Println("versions:", rows, stopped)
}
`

// What PHP answers differently from 8.3 to 8.6 (php/tests/fixtures/php-versions.json), by the
// generated services-app's runtime: an app of one version gets that version's answer, and an app of
// all four the answer they share or the 501.
func TestVersionRulesAnswerAsPHP(t *testing.T) {
	answers, err := filepath.Abs("../../../../php/tests/fixtures/php-versions.json")
	if err != nil {
		t.Fatal(err)
	}
	dir := t.TempDir()
	if err := os.CopyFS(dir, os.DirFS("../golden/services-app")); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(filepath.Join(dir, "phprt", "answers_test.go"), []byte(versionsProgram), 0o600); err != nil {
		t.Fatal(err)
	}
	run := exec.CommandContext(t.Context(), "go", "test", "-count=1", "-v", "-run", "^TestVersionAnswers$", "./phprt")
	run.Dir = dir
	run.Env = append(os.Environ(), "PHP_ANSWERS="+answers)
	out, err := run.CombinedOutput()
	if err != nil {
		t.Fatalf("%v: %.4000s", err, out)
	}
	if !strings.Contains(string(out), versionsRun) {
		t.Errorf("the run says:\n%.2000s\nwant %q", out, versionsRun)
	}
}

// The cases this target runs, and those the versions answer differently.
const versionsRun = "versions: 1063 205\n"
