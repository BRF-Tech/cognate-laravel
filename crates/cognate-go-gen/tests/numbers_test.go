package phprt

import (
	"encoding/base64"
	"encoding/json"
	"fmt"
	"math"
	"os"
	"slices"
	"strconv"
	"testing"

	"app/php"
)

type numberResult struct {
	PHP    []string
	Value  []any
	Throws []string
	Raised [][]string
}

func vectorNum(arg []any) (php.Num, bool) {
	if len(arg) == 2 {
		text, _ := arg[1].(string)
		switch arg[0] {
		case "int":
			i, err := strconv.ParseInt(text, 10, 64)
			return php.Num{I: i}, err == nil
		case "float":
			bits, err := strconv.ParseUint(text, 16, 64)
			return php.Num{F: math.Float64frombits(bits), Float: true}, err == nil
		}
	}
	return php.Num{}, false
}

func taggedNum(n php.Num) []any {
	if n.Float {
		return []any{"float", fmt.Sprintf("%016x", math.Float64bits(n.F))}
	}
	return []any{"int", strconv.FormatInt(n.I, 10)}
}

func numericAnswer(op string, a, b php.Num, version int) (value []any, err error) {
	defer php.Raised(&err)
	var n php.Num
	switch op {
	case "add":
		n = php.NumAdd(a, b)
	case "sub":
		n = php.NumSub(a, b)
	case "mul":
		n = php.NumMul(a, b)
	case "json_encode":
		s, ok := php.NumJSON(a, b.I)
		if !ok {
			return []any{"bool", false}, nil
		}
		return []any{"str", base64.StdEncoding.EncodeToString([]byte(s))}, nil
	case "to_str":
		return []any{"str", base64.StdEncoding.EncodeToString([]byte(php.NumText(a)))}, nil
	case "identical":
		return []any{"bool", php.NumSame(a, b)}, nil
	case "lt", "le", "eq", "spaceship":
		order, ok := php.NumCmp(a, b)
		switch op {
		case "lt":
			return []any{"bool", ok && order < 0}, nil
		case "le":
			return []any{"bool", ok && order <= 0}, nil
		case "eq":
			return []any{"bool", ok && order == 0}, nil
		default:
			n.I = order
		}
	case "neg":
		n = php.NumNeg(a)
	case "to_int":
		n.I = php.NumInt(a)
	case "key":
		var k Value = a.I
		if a.Float {
			k = a.F
		}
		n.I = KeyOf(k).(int64)
	case "round":
		f := float64(a.I)
		if a.Float {
			f = a.F
		}
		n.Float = true
		if version == 83 {
			n.F = round83(f, b.I)
		} else {
			n.F = round84(f, b.I)
		}
	default:
		panic(op)
	}
	return taggedNum(n), nil
}

func readNumber(text string) (n php.Num, err error) {
	defer php.Raised(&err)
	return php.NumFromJSON(text), nil
}

func TestPHPNumbers(t *testing.T) {
	var vectors struct {
		Cases []struct {
			Op      string
			Args    [][]any
			Results []numberResult
		}
	}
	data, err := os.ReadFile("../../../../../cognate-gen/tests/fixtures/php-values.json")
	if err != nil {
		t.Fatal(err)
	}
	if err = json.Unmarshal(data, &vectors); err != nil {
		t.Fatal(err)
	}
	checked := 0
	for _, c := range vectors.Cases {
		if c.Op != "json_decode" || c.Args[0][0] != "str" {
			continue
		}
		raw, err := base64.StdEncoding.DecodeString(c.Args[0][1].(string))
		if err != nil {
			t.Fatal(err)
		}
		got, err := readNumber(string(raw))
		for _, r := range c.Results {
			if _, ok := vectorNum(r.Value); ok {
				if err != nil || !slices.Equal(taggedNum(got), r.Value) {
					t.Fatalf("decode %q: %v %v, expected %v", raw, got, err, r.Value)
				}
				checked++
			} else if err == nil || php.Caught(err).Classes[0] != php.NotTranslatedClass {
				t.Fatalf("accepted %q", raw)
			}
		}
	}
	if checked != 12 || php.NumFromJSON("-0") != (php.Num{I: 0}) || !math.IsInf(php.NumFromJSON("1e999").F, 1) {
		t.Fatal("JSON numbers")
	}
	for _, s := range []string{"-", "01", "1.", "1e+", "Infinity", "+.5", "0x10"} {
		if _, err := readNumber(s); err == nil {
			t.Fatalf("accepted %q", s)
		}
	}
	saved := php.Versions
	defer func() { php.Versions = saved }()
	php.Versions = []int{83, 84, 85}
	if php.NumInt(php.Num{F: -1.5, Float: true}) != -1 || php.NumText(php.Num{F: math.Inf(1), Float: true}) != "INF" {
		t.Fatal("consistent results across versions")
	}
	for op, f := range map[string]float64{"to_int": 1e19, "to_str": math.NaN()} {
		_, err := numericAnswer(op, php.Num{F: f, Float: true}, php.Num{}, 0)
		if err == nil || php.Caught(err).Classes[0] != php.NotTranslatedClass {
			t.Fatalf("%s: expected a version disagreement", op)
		}
	}
	for _, version := range []int{83, 84, 85} {
		label := fmt.Sprintf("8.%d", version%10)
		php.Versions = []int{version}
		counts := map[string]int{}
		differences := 0
		for _, c := range vectors.Cases {
			switch c.Op {
			case "add", "sub", "mul", "neg", "to_int", "key", "round", "to_str", "json_encode", "identical", "lt", "le", "eq", "spaceship":
			default:
				continue
			}
			a, ok := vectorNum(c.Args[0])
			if !ok {
				continue
			}
			var b php.Num
			if len(c.Args) > 1 {
				b, ok = vectorNum(c.Args[1])
				if !ok {
					continue
				}
			}
			i := slices.IndexFunc(c.Results, func(r numberResult) bool { return slices.Contains(r.PHP, label) })
			if i < 0 {
				t.Fatalf("missing PHP %s", label)
			}
			expected := c.Results[i]
			got, err := numericAnswer(c.Op, a, b, version)
			wantErr := expected.Throws
			for _, w := range expected.Raised {
				if w[0] == "warning" {
					wantErr = []string{"ErrorException", w[1]}
					break
				}
			}
			counts[c.Op]++
			if len(wantErr) > 0 {
				if err != nil {
					ex := php.Caught(err)
					if ex.Classes[0] == wantErr[0] && ex.Message == wantErr[1] {
						continue
					}
				}
			} else if err == nil && slices.Equal(got, expected.Value) {
				continue
			}
			if differences < 8 {
				t.Errorf("%s %s %v: %v %v, expected %+v", label, c.Op, c.Args, got, err, expected)
			}
			differences++
		}
		t.Logf("%s %v differences=%d", label, counts, differences)
		for _, op := range []string{"add", "sub", "mul", "eq", "identical", "le", "lt", "spaceship"} {
			if counts[op] != 625 {
				t.Fatalf("missing %s inputs", op)
			}
		}
		for _, op := range []string{"neg", "key", "to_int", "to_str"} {
			if counts[op] != 42 {
				t.Fatalf("missing %s inputs", op)
			}
		}
		if counts["round"] != 210 || counts["json_encode"] != 168 {
			t.Fatal("missing numeric inputs")
		}
	}
}
