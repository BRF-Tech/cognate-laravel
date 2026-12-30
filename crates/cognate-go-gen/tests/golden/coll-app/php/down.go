package php

import (
	"encoding/json"
	"errors"
	"io/fs"
	"net/http"
	"os"
	"path/filepath"

	"go.laravel.com/config"
	"go.laravel.com/web"
)

// Down closes this app where `php artisan down` closes PHP: PreventRequestsDuringMaintenance over the file
// that command writes. A request that goes to PHP gets PHP's own answer. `--secret` and `--redirect` are PHP's
// alone: here such a visitor gets the 503.
type Down struct {
	File string
	// Except has the paths PHP's own middleware leaves open, as php-facts read them. The file has the list of
	// the moment the command ran, and an old or edited one opens nothing PHP keeps closed.
	Except []string
}

// DownFile is storage/framework/down under the base path, or the file COGNATE_DOWN_FILE names where PHP's
// storage is elsewhere.
func DownFile(cfg *config.Config, env *config.Env) string {
	file := env.String("COGNATE_DOWN_FILE", "")
	switch {
	case file == "":
		return cfg.App.StoragePath("framework", "down")
	case filepath.IsAbs(file):
		return file
	}

	return filepath.Join(cfg.App.BasePath, file)
}

// Handle answers every request while the file is there.
func (d Down) Handle(r *web.Request, next web.Next) *web.Response {
	text, err := os.ReadFile(d.File)
	if errors.Is(err, fs.ErrNotExist) {
		return next(r)
	}
	var down struct {
		Except         []string
		Status         int
		Template       *string
		Retry, Refresh any
	}
	// A file that can't be read closes the app as well.
	if err != nil || json.Unmarshal(text, &down) != nil {
		AnsweredEarly(r)

		return Abort(http.StatusServiceUnavailable, "Service Unavailable")
	}
	if len(down.Except) > 0 && len(d.Except) > 0 && r.Is(down.Except...) && r.Is(d.Except...) {
		return next(r)
	}
	// The route the connector named isn't checked: a request with a wrong name gets this answer too,
	// which has nothing of any route's.
	AnsweredEarly(r)
	status := down.Status
	if status < 100 || status > 999 {
		status = http.StatusServiceUnavailable
	}
	var res *web.Response
	// Only a page has the command's --render.
	if down.Template != nil && !ExpectsJSON(r) {
		res = web.HTML(*down.Template)
		res.Status = status
		if res.Header == nil {
			res.Header = http.Header{}
		}
		res.Header.Set("Content-Type", "text/html; charset=utf-8")
	} else {
		res = Abort(status, "Service Unavailable")
	}
	for name, value := range map[string]any{"Retry-After": down.Retry, "Refresh": down.Refresh} {
		switch value.(type) {
		case float64, string:
			res = res.WithHeader(name, Str(value))
		}
	}

	return res
}
