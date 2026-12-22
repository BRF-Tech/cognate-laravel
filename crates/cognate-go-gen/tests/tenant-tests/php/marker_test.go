package php

import "testing"

// The disabled case runs the real environment check first. For the enabled
// case seed its process-local cache without creating a marker on disk.
func EnableReplayForPoolTest(t *testing.T, token string) {
	t.Helper()
	if IsReplayCopy() {
		t.Fatal("expected replay to be off")
	}
	tokenText = token
	t.Cleanup(func() { tokenText = "" })
}
