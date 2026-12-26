// This file is visible only to the tenant integration test's Go overlay.
package bridgeapp

import (
	"encoding/json"
	"strconv"
	"testing"

	"github.com/brf-tech/cognate-laravel/go/bridge"
	"go.laravel.com/config"
	"go.laravel.com/db"
)

// Use the generated schema cache and its normal per-connection initialization.
// The test supplies only the context that PHP would return.
func TenantPoolsForTest(t *testing.T, url string) func(string) (*db.DB, error) {
	before, cache := Database, tenants
	Database = config.Connection{URL: url, MaxConnections: 3}
	tenants = map[string]*db.DB{}
	t.Cleanup(func() {
		for _, conn := range tenants {
			conn.Close()
		}
		Database, tenants = before, cache
	})

	return func(schema string) (*db.DB, error) {
		return tenantConnection(&bridge.PhpContext{Data: map[string]json.RawMessage{
			"connection": json.RawMessage(strconv.Quote(DefaultConnection)),
			"schema":     json.RawMessage(strconv.Quote(schema)),
		}})
	}
}
