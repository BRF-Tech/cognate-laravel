package php

import (
	"strings"
	"testing"
)

func TestQueuedJobsNameTheirWorker(t *testing.T) {
	for want, args := range map[string][]string{
		"serve":       {"-q"},
		"cache:clear": {"-q", "cache:clear"},
		"migrate":     {"-n", "--quiet=true", "migrate", "--force"},
		"help":        {"-q", "--help"},
	} {
		if got := Command(args); got != want {
			t.Errorf("%v: %q", args, got)
		}
	}
	database := queueTarget{"database", "database", false}
	for _, args := range [][]string{nil, {"serve"}, {"--port=80"}} {
		if note := workerNote(args, database); !strings.Contains(note, "`queue:work database`") {
			t.Errorf("%v: %q", args, note)
		}
	}
	if note := workerNote([]string{"queue:work"}, database); note != "" {
		t.Errorf("the worker itself: %q", note)
	}
	if note := workerNote(nil, queueTarget{"sync", "sync", false}); note != "" {
		t.Errorf("sync: %q", note)
	}
}
