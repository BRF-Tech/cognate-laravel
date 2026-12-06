package connector

import (
	"context"
	"net"
	"net/http"
	"sync"
	"time"
)

// appHealth is what the connector knows of an app's health.
type appHealth struct {
	mu        sync.Mutex
	up        bool
	failures  int
	checkedAt time.Time
	lastError string
}

// state is a copy of the app's health.
type state struct {
	Up        bool   `json:"up"`
	Failures  int    `json:"failures"`
	CheckedAt string `json:"checked_at,omitempty"`
	LastError string `json:"last_error,omitempty"`
}

func (h *appHealth) record(err error, downAfter int, at time.Time) {
	h.mu.Lock()
	defer h.mu.Unlock()
	h.checkedAt = at
	if err == nil {
		h.up, h.failures, h.lastError = true, 0, ""

		return
	}
	h.failures++
	h.lastError = err.Error()
	if h.failures >= downAfter {
		h.up = false
	}
}

func (h *appHealth) state() state {
	h.mu.Lock()
	defer h.mu.Unlock()
	s := state{Up: h.up, Failures: h.failures, LastError: h.lastError}
	if !h.checkedAt.IsZero() {
		s.CheckedAt = h.checkedAt.UTC().Format(time.RFC3339)
	}

	return s
}

// probe checks one app: PHP through the bridge's signed GET health, an upstream with an HTTP
// GET of its health path (any HTTP answer is alive) or, without one, a TCP or Unix connect.
func (c *Connector) probe(ctx context.Context, name string) error {
	ctx, cancel := context.WithTimeout(ctx, c.cfg.Timeout)
	defer cancel()
	if name == PHP {
		_, err := c.php.Health(ctx)

		return err
	}
	up := c.upstreams[name]
	if up.app.Health == "" {
		var dialer net.Dialer
		conn, err := dialer.DialContext(ctx, up.network, up.address)
		if err != nil {
			return err
		}

		return conn.Close()
	}
	request, err := http.NewRequestWithContext(ctx, http.MethodGet, "http://"+up.urlHost+up.app.Health, nil)
	if err != nil {
		return err
	}
	request.Header["User-Agent"] = []string{"cognate-connector health"}
	response, err := up.transport.RoundTrip(request)
	if err != nil {
		return err
	}

	return response.Body.Close()
}

// probeAll probes every app once.
func (c *Connector) probeAll(ctx context.Context) {
	var wg sync.WaitGroup
	for name, h := range c.health {
		wg.Go(func() {
			h.record(c.probe(ctx, name), c.cfg.DownAfter, time.Now())
		})
	}
	wg.Wait()
}

// watch probes every app at every interval until ctx ends.
func (c *Connector) watch(ctx context.Context) {
	ticker := time.NewTicker(c.cfg.HealthInterval)
	defer ticker.Stop()
	for {
		select {
		case <-ctx.Done():
			return
		case <-ticker.C:
			c.probeAll(ctx)
		}
	}
}

// up reports whether an app is up as far as the probes know.
func (c *Connector) up(name string) bool {
	h, ok := c.health[name]

	return ok && h.state().Up
}
