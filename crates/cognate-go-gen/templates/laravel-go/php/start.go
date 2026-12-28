package php

import (
	"fmt"
	"strings"

	"go.laravel.com/config"
)

// StartConnection stops the start of the app when a setting that names a query's connection names
// one the app doesn't set up, or none: it would be so for every request. variable is the
// environment variable of the setting key ("" without one), fallback its value without the
// variable, and own the name of the app's one connection.
func StartConnection(env *config.Env, key, variable, fallback, own string) {
	name, setting := fallback, "config('"+key+"')"
	if variable != "" {
		setting = variable + " (" + setting + ")"
		if raw, set := env.Lookup(variable); set {
			name = envName(raw)
		}
	}
	if name == "" || name != own {
		panic(fmt.Sprintf("%s names the database connection `%s`, which this app doesn't set up: it has the one DB_CONNECTION names, `%s`", setting, name, own))
	}
}

// envName is PHP's env() of a variable's text, as text.
func envName(raw string) string {
	switch strings.ToLower(raw) {
	case "true", "(true)":
		return "1"
	case "false", "(false)", "empty", "(empty)", "null", "(null)":
		return ""
	}
	if len(raw) > 1 && raw[0] == '"' && raw[len(raw)-1] == '"' {
		return raw[1 : len(raw)-1]
	}

	return raw
}
