package php

import (
	"context"
	"fmt"
	"net/http"
	"os"
	"strings"

	"go.laravel.com/config"
	"go.laravel.com/web"
)

// StartQueue stops the start of the app when it can't send a job one of its routes may send: it
// would be so for every request (QueueReady). A command that doesn't serve starts, `migrate` first
// of all, which makes the tables.
func StartQueue(app interface {
	Config() *config.Config
	Context(ctx context.Context) context.Context
}, sites ...QueueSite,
) {
	args := os.Args[1:]
	serves := len(args) == 0 || args[0] == "serve" || strings.HasPrefix(args[0], "-")
	// `go test` runs its own program, whose flags start so.
	tested := len(args) > 0 && strings.HasPrefix(args[0], "-test.")
	if !serves || tested || app.Config().App.Env == config.Testing {
		return
	}
	ctx := app.Context(context.Background())
	// Laravel Go reads the URL of any request, so an empty one won't do.
	request, err := http.NewRequestWithContext(ctx, http.MethodGet, "/", nil)
	if err != nil {
		panic(err)
	}
	r := web.NewRequest(request).WithContext(ctx)
	if err := QueueReady(r, sites...); err != nil {
		panic(fmt.Sprintf("the app can't send its jobs, so it doesn't start (QUEUE_CONNECTION, config/queue.php): %v", err))
	}
}
