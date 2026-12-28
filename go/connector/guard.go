package connector

import (
	"os"

	"github.com/brf-tech/cognate-laravel/go/bridge"
)

// Direct PHP routes, fallbacks and signed reroutes all enter ForwardRouted.
// Configure the same guard there, after routing, without filtering requests
// that go to a generated app or consuming the connector's replay buffer.
func configurePHPGuard(cfg *bridge.Config) {
	cfg.ForwardGuard.ReadSettings(os.LookupEnv)
}
