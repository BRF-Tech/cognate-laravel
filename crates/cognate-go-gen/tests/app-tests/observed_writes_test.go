package apptests

// Find-or-creates of models with observers: crates/cognate-gen/tests/fixtures/observed-writes.json
// holds Laravel's own answers to the fixture's `BuoyController`, and the rows each request leaves
// (observed-writes.php writes them), over the rows of observed-writes-rows.json.

import (
	"strings"
	"testing"
)

func TestFindOrCreateRunsTheObserversAsPHP(t *testing.T) {
	writtenCases(t, "observed-writes", 47, func(c writtenCase, status int, body, before, after string) bool {
		// An observer that can stop the insert isn't translated: the whole action answers 501.
		if strings.HasSuffix(c.Path, "/slips") {
			return status == 501 && after == before
		}

		return status == c.Status && after == c.Rows && (status == 500 || body == c.Body)
	})
}
