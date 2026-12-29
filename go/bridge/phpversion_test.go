package bridge

import (
	"context"
	"testing"
	"time"
)

func TestPHPVersionIsAskedOnce(t *testing.T) {
	s := newStandin(t, false)
	client := s.client(t, nil)
	ctx := context.Background()
	health, err := client.Health(ctx)
	if err != nil {
		t.Fatal(err)
	}
	minor := health.PHP[:3]
	before := s.healthCalls.Load()
	same := &PHPVersion{Minor: minor}
	other := &PHPVersion{Minor: "7.4"}
	for range 3 {
		if !same.Confirmed(ctx, client) {
			t.Errorf("PHP %s isn't %s", health.PHP, minor)
		}
		if other.Confirmed(ctx, client) {
			t.Errorf("PHP %s is 7.4", health.PHP)
		}
	}
	if asked := s.healthCalls.Load() - before; asked != 2 {
		t.Errorf("asked %d times, want once for each", asked)
	}
}

func TestPHPVersionWithoutAnAnswerWaits(t *testing.T) {
	s := newStandin(t, false)
	client := s.client(t, nil)
	gone, cancel := context.WithCancel(context.Background())
	cancel()
	v := &PHPVersion{Minor: "7.4"}
	if v.Confirmed(gone, client) || v.known {
		t.Error("known without an answer")
	}
	before := s.healthCalls.Load()
	if v.Confirmed(context.Background(), client) || s.healthCalls.Load() != before {
		t.Error("asked again at once")
	}
	v.asked = time.Now().Add(-phpVersionRetry)
	if v.Confirmed(context.Background(), client) || !v.known {
		t.Error("not asked again later")
	}
}
