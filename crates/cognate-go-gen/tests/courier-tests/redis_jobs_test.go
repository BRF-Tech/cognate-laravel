package bootstrap_test

import (
	"context"
	"fmt"
	"net/http"
	"net/http/httptest"
	"os"
	"slices"
	"strings"
	"testing"

	"go.laravel.com/console"
	"go.laravel.com/db"
	"go.laravel.com/redis"
	"go.laravel.com/web"

	"app/handlers"
	"app/php"
)

// ownNames is what the app's queues start with where PHP's Redis prefix is `parcels_`.
const ownNames = "cognate_go_parcels_5bcbe221d9c1:"

type redisCase struct {
	Server, Path, Body, Rows, Sent, Done string
	Status, Failed                       int
}

// PHP's own keys, with a prefix of its and without one, and under the names Redis Cluster's queues have.
var phpKeys = []string{"queues:default", "queues:{default}", "parcels-database-queues:default", "queues:slow", "queues:{slow}"}

// TestRedisQueuedJobsRunAsPHP reads redis-jobs.json (redis-jobs.php writes it): the jobs of the
// `redis` queue with the server up, with a Redis connection PHP hasn't got, and with the server down.
func TestRedisQueuedJobsRunAsPHP(t *testing.T) {
	port := os.Getenv("COGNATE_TEST_REDIS_PORT")
	if port == "" {
		t.Skip("no COGNATE_TEST_REDIS_PORT")
	}
	var cases []redisCase
	readFixture(t, "redis-jobs.json", &cases)
	var c *courier
	// start makes the server's app. A process has one app: the last one made is the one its cases run in.
	start := func(server string) {
		t.Helper()
		for name, value := range map[string]string{
			"APP_NAME": "parcels", "REDIS_URL": "", "REDIS_HOST": "127.0.0.1", "REDIS_PORT": port,
			"REDIS_PREFIX": "parcels_", "COGNATE_QUEUE_PREFIX": "", "REDIS_QUEUE_CONNECTION": "default",
		} {
			t.Setenv(name, value)
		}
		switch server {
		case "undefined":
			t.Setenv("REDIS_QUEUE_CONNECTION", "nowhere")
		case "down":
			t.Setenv("REDIS_PORT", "1")
		}
		c = newCourier(t, "redis", "go")
	}
	start("up")
	ctx := c.app.Context(t.Context())
	client := redis.Connection(ctx, "cognate_queue_default")
	for _, key := range phpKeys {
		if err := client.Del(ctx, key).Err(); err != nil {
			t.Fatal(err)
		}
		if err := client.RPush(ctx, key, `{"job":"PHP's"}`).Err(); err != nil {
			t.Fatal(err)
		}
	}
	for _, want := range namedQueues(t, "redis") {
		c.reset(true)
		clearJobs(t, ctx, client)
		c.sendTo(want.Queue)
		if n, err := client.LLen(ctx, "queues:{"+ownNames+want.On+"}").Result(); err != nil || n != 1 {
			t.Errorf("onQueue(%q): %d jobs on PHP's queue %q, %v", want.Queue, n, want.On, err)
		}
	}
	seen := map[string]bool{"up": true}
	for _, want := range cases {
		if !seen[want.Server] {
			seen[want.Server] = true
			start(want.Server)
		}
		t.Run(want.Server+want.Path, func(t *testing.T) {
			c.t = t
			c.reset(true)
			if want.Server == "up" {
				clearJobs(t, ctx, client)
			}
			res := c.post(want.Path)
			if res.Code != want.Status || res.Body.String() != want.Body {
				t.Errorf("%d %s\nPHP %d %s", res.Code, res.Body, want.Status, want.Body)
			}
			rows := func() string { return c.text(c.setup.Parcels) + " / " + c.text(c.setup.Marks) }
			if got := rows(); got != want.Rows {
				t.Errorf("after the request\ngot  %s\nPHP  %s", got, want.Rows)
			}
			if want.Server != "up" {
				return
			}
			waiting := func(queue string) int64 {
				n, err := client.LLen(ctx, "queues:{"+ownNames+queue+"}").Result()
				if err != nil {
					t.Fatal(err)
				}

				return n
			}
			if got := fmt.Sprintf("default:%d;slow:%d", waiting("default"), waiting("slow")); got != want.Sent {
				t.Errorf("sent %s, PHP's %s", got, want.Sent)
			}
			var out strings.Builder
			err := c.app.Call(t.Context(), console.New(strings.NewReader(""), &out, &out), "queue:work", "redis", "--stop-when-empty", "--sleep=0", "--queue="+ownNames+"default,"+ownNames+"slow")
			if err != nil {
				t.Fatalf("queue:work: %v\n%s", err, out.String())
			}
			if got, failed := rows(), c.failed(); got != want.Done || failed != want.Failed {
				t.Errorf("after the worker\ngot  %s, %d failed\nPHP  %s, %d failed", got, failed, want.Done, want.Failed)
			}
		})
	}
	if len(seen) != 3 {
		t.Errorf("servers %v", seen)
	}
	for _, key := range phpKeys {
		if left, err := client.LRange(ctx, key, 0, -1).Result(); err != nil || len(left) != 1 || left[0] != `{"job":"PHP's"}` {
			t.Errorf("PHP's %s: %q, %v", key, left, err)
		}
	}
}

type namedQueue struct{ Driver, Queue, On string }

// namedQueues are the queues a job names in redis-names.json, and those PHP sends it to.
func namedQueues(t *testing.T, driver string) []namedQueue {
	t.Helper()
	var names struct{ Queues []namedQueue }
	readFixture(t, "redis-names.json", &names)
	all := slices.DeleteFunc(names.Queues, func(q namedQueue) bool { return q.Driver != driver })
	if len(all) != 5 {
		t.Fatalf("%d queues", len(all))
	}

	return all
}

// sendTo sends a job to a queue of the default connection.
func (c *courier) sendTo(queue string) {
	c.t.Helper()
	r := web.NewRequest(httptest.NewRequest(http.MethodPost, "/", nil)).WithContext(c.app.Context(c.t.Context()))
	if err := php.Dispatch(r, handlers.JobMarkParcel{ParcelId: 1, Label: "named"}, php.JobSend{Queue: queue}); err != nil {
		c.t.Fatalf("onQueue(%q): %v", queue, err)
	}
}

// PHP takes the queue names "" and "0" for none.
func TestQueuedJobsWithoutAQueueNameTakeTheConnections(t *testing.T) {
	c := newCourier(t, "database", "go")
	for _, want := range namedQueues(t, "database") {
		c.reset(true)
		c.sendTo(want.Queue)
		got, err := db.SelectOne[string](c.rows, "SELECT queue FROM cognate_go_jobs")
		if err != nil || got != want.On {
			t.Errorf("onQueue(%q): %q, PHP's %q, %v", want.Queue, got, want.On, err)
		}
	}
}

// clearJobs takes the app's own keys away.
func clearJobs(t *testing.T, ctx context.Context, client redis.Client) {
	t.Helper()
	keys, err := client.Keys(ctx, "queues:{"+ownNames+"*").Result()
	if err == nil && len(keys) > 0 {
		err = client.Del(ctx, keys...).Err()
	}
	if err != nil {
		t.Fatal(err)
	}
}
