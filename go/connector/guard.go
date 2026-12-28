package connector

import (
	"encoding/json"
	"log/slog"
	"os"

	"github.com/brf-tech/cognate-laravel/go/bridge"
)

// ForwardGuard lists what the PHP app's routes read of a request that the check before PHP doesn't let
// through by itself (docs/bridge.md): headers, and the routes that take files or a raw body.
type ForwardGuard struct {
	Headers []string `json:"headers,omitempty"`
	Raw     []string `json:"raw,omitempty"`
	Uploads []string `json:"uploads,omitempty"`
}

// configurePHPGuard sets the check of every request that goes to PHP: direct routes, fallbacks and
// signed reroutes all enter ForwardRouted. A request for a generated app isn't checked.
//
// The table lists what PHP's routes read, and the environment adds to it. A table from before the list
// has none: files and raw bodies then pass on every route.
func configurePHPGuard(cfg *bridge.Config, table *Table, log *slog.Logger) error {
	guard := &cfg.ForwardGuard
	guard.ReadSettings(os.LookupEnv)
	if table.ForwardGuard == nil {
		if guard.Policy == "" && len(guard.Raw)+len(guard.Uploads) == 0 && !guard.Disabled {
			log.Warn("the table doesn't list the PHP routes that take files or raw bodies, so every one may: generate the apps again from new php-facts and compile the table again, or set COGNATE_BRIDGE_FORWARD_UPLOADS and COGNATE_BRIDGE_FORWARD_RAW")
		}

		return nil
	}
	policy, err := json.Marshal(struct {
		*ForwardGuard
		Routes []Route `json:"routes"`
	}{table.ForwardGuard, table.Routes})
	if err != nil {
		return err
	}
	guard.Embedded = string(policy)

	return nil
}
