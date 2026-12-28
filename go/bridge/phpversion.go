package bridge

import (
	"context"
	"log/slog"
	"strings"
	"sync"
	"time"
)

// phpVersionRetry is how long after a question without an answer the next one waits.
const phpVersionRetry = 5 * time.Second

// PHPVersion is the PHP version a generated app was made for (cargo cognate-go generate --php),
// until and after PHP's own health answer says which one it runs. The answer counts for the life of
// the process: restart the app after a PHP upgrade.
type PHPVersion struct {
	// Minor is the version, such as "8.4".
	Minor string

	mu    sync.Mutex
	known bool
	same  bool
	asked time.Time
}

// Confirmed reports whether PHP runs this minor version. It is asked until it answers once; false
// till then, also for the requests that come while it is being asked. Another version is logged once.
func (v *PHPVersion) Confirmed(ctx context.Context, c *Client) bool {
	v.mu.Lock()
	if v.known || !v.asked.IsZero() && time.Since(v.asked) < phpVersionRetry {
		defer v.mu.Unlock()

		return v.same
	}
	v.asked = time.Now()
	v.mu.Unlock()

	health, err := c.Health(ctx)
	if err != nil {
		return false
	}
	v.mu.Lock()
	defer v.mu.Unlock()
	if !v.known {
		v.known, v.same = true, strings.HasPrefix(health.PHP, v.Minor+".")
		if !v.same {
			slog.Warn("cognate: the app was generated with `--php=" + v.Minor + "` and PHP runs " + health.PHP + ": PHP answers the routes that depend on the version. Generate the app again for the version PHP runs.")
		}
	}

	return v.same
}
