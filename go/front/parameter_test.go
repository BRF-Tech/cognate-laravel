package front

import (
	"net/http/httptest"
	"testing"
)

func TestAParameterIsTheDecodedTextOfThePath(t *testing.T) {
	const id = "GET|HEAD notes/{note}/{page?}"
	routes, err := New([]Route{{ID: id, Methods: []string{"GET", "HEAD"}, Regex: "(?s)^/notes/(?P<note>[^/]+)(?:/(?P<page>[^/]+))?$"}}, "")
	if err != nil {
		t.Fatal(err)
	}
	for _, c := range []struct {
		target, name string
		want         any
	}{
		{"/notes/%200x1F?note=2", "note", " 0x1F"},
		{"/notes/7/2/", "page", "2"},
		{"/notes/7", "page", nil},
		{"/notes/7", "other", nil},
	} {
		if got := routes.Parameter(httptest.NewRequest("GET", c.target, nil), id, c.name); got != c.want {
			t.Errorf("%s of %s: %v, want %v", c.name, c.target, got, c.want)
		}
	}
}
