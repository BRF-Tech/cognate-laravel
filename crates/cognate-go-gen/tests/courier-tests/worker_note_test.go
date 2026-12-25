package php

import (
	"strings"
	"testing"
)

func TestQueuedJobsNameTheirWorker(t *testing.T) {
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
