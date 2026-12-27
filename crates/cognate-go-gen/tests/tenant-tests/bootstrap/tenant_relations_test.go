package bootstrap_test

// Relations between models of the central connection, with a tenant open and closed:
// crates/cognate-gen/tests/fixtures/tenant-relations.json is what Laravel and stancl/tenancy answer
// the fixture's `KeyOwnerController`. The tenant's schema has tables of the same names with other rows.

import (
	"net/http"
	"net/http/httptest"
	"testing"
)

func TestCentralModelsAreRelatedOnTheCentralConnection(t *testing.T) {
	a := newTenantApp(t, "sync", "pgsql")
	var own struct{ Create []string }
	read(t, "tenant-relations-rows.json", &own)
	a.run(own.Create)
	var cases []struct {
		Tenant, Path, Body string
		Status             int
	}
	read(t, "tenant-relations.json", &cases)
	if len(cases) != 30 {
		t.Fatalf("%d cases", len(cases))
	}
	for _, want := range cases {
		req := httptest.NewRequest(http.MethodGet, want.Path, nil)
		req.Header.Set("Accept", "application/json")
		if want.Tenant != "" {
			req.Header.Set("X-Access-Key", want.Tenant)
		}
		res := httptest.NewRecorder()
		a.app.ServeHTTP(res, req)
		// The fixture's own exception handler writes the body of a 404, which PHP's app here hasn't.
		if res.Code != want.Status || res.Code == http.StatusOK && res.Body.String() != want.Body {
			t.Errorf("%s in %q: %d %s, want %d %s", want.Path, want.Tenant, res.Code, res.Body, want.Status, want.Body)
		}
	}
}
