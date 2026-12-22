package apptests

import (
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"testing"
)

// The generated apps' phprt/round.go, built as a program that reads the answers PHP gave.
const roundProgram = `package main

import (
	"bufio"
	"fmt"
	"math"
	"os"
	"strconv"
	"strings"
)

func bits(text string, itself float64) float64 {
	if text == "=" {
		return itself
	}
	n, err := strconv.ParseUint(text, 16, 64)
	if err != nil {
		panic(err)
	}

	return math.Float64frombits(n)
}

func same(a, b float64) bool {
	return math.Float64bits(a) == math.Float64bits(b) || math.IsNaN(a) && math.IsNaN(b)
}

func main() {
	file, err := os.Open(os.Args[1])
	if err != nil {
		panic(err)
	}
	lines := bufio.NewScanner(file)
	rows, differ, wrong := 0, 0, 0
	for lines.Scan() {
		if strings.HasPrefix(lines.Text(), "#") {
			continue
		}
		cells := strings.Fields(lines.Text())
		var value float64
		if text, ok := strings.CutPrefix(cells[0], "int:"); ok {
			n, err := strconv.ParseInt(text, 10, 64)
			if err != nil {
				panic(err)
			}
			value = float64(n)
		} else {
			value = bits(cells[0], 0)
		}
		for _, cell := range cells[1:] {
			parts := strings.Split(cell, ":")
			places, err := strconv.ParseInt(parts[0], 10, 64)
			if err != nil {
				panic(err)
			}
			old := bits(parts[1], value)
			now := bits(parts[len(parts)-1], value)
			rows++
			if !same(round83(value, places), old) || !same(round84(value, places), now) {
				wrong++
				fmt.Println("round", cells[0], cell, round83(value, places), round84(value, places))
			}
			if math.IsNaN(value) {
				continue
			}
			answer, settled := roundFor(roundsBoth, value, places)
			if settled != (len(parts) == 2) || settled && !same(answer, now) {
				wrong++
				fmt.Println("both", cells[0], cell, answer, settled)
			}
			if !settled {
				differ++
			}
		}
	}
	fmt.Println(rows, differ, wrong)
}
`

// round() of every value PHP 8.3 and PHP 8.4 to 8.6 were asked
// (php/tests/fixtures/round-answers.txt), by both rules, and by an app that admits both.
func TestRoundAnswersAsPHP(t *testing.T) {
	source, err := os.ReadFile("../../templates/laravel-go/phprt/round.go")
	if err != nil {
		t.Fatal(err)
	}
	answers, err := filepath.Abs("../../../../php/tests/fixtures/round-answers.txt")
	if err != nil {
		t.Fatal(err)
	}
	dir := t.TempDir()
	for name, text := range map[string]string{
		"go.mod":   "module round\n\ngo 1.24\n",
		"round.go": strings.Replace(string(source), "package phprt", "package main", 1),
		"main.go":  roundProgram,
	} {
		if err := os.WriteFile(filepath.Join(dir, name), []byte(text), 0o600); err != nil {
			t.Fatal(err)
		}
	}
	run := exec.CommandContext(t.Context(), "go", "run", ".", answers)
	run.Dir = dir
	out, err := run.CombinedOutput()
	if err != nil {
		t.Fatalf("%v: %s", err, out)
	}
	if got := strings.TrimSpace(string(out)); got != "48788 12888 0" {
		t.Errorf("rows, rows the versions answer differently, wrong answers:\n%.2000s\nwant 48788 12888 0", got)
	}
}
