package bridge

import (
	"context"
	"crypto/sha256"
	"encoding/hex"
	"encoding/json"
	"fmt"
	"net/http"
	"reflect"
	"time"

	"go.laravel.com/cache"
)

// SharedStore declares that store is shared by every process of a host, so [NewHost] takes it
// although it can't tell by the store's type. The host keeps the nonces it accepted and the
// outcomes of Idempotency-Key calls in it: a store each process keeps for itself would accept a
// replayed request in another process. Declare only a store that really is shared (or a host
// that runs as one process, such as a test).
func SharedStore(store cache.Store) cache.Store {
	return sharedStore{store}
}

type sharedStore struct {
	cache.Store
}

// checkStore refuses a store that isn't known to be shared by the host's processes: Laravel Go's
// database and Redis stores are, its memory and discard stores aren't, a failover store can't
// be told (its members aren't exported), and an unknown type needs [SharedStore].
func checkStore(store cache.Store) (cache.Store, error) {
	switch store := store.(type) {
	case nil:
		return nil, &ConfigError{Reason: "the host needs HostConfig.Store, a cache store shared by all its processes (database or redis), for nonces and Idempotency-Key outcomes"}
	case sharedStore:
		if store.Store == nil {
			return nil, &ConfigError{Reason: "SharedStore(nil) isn't a store"}
		}

		return store.Store, nil
	case *cache.DatabaseStore:
		return store, nil
	case *cache.MemoryStore, *cache.DiscardStore:
		return nil, &ConfigError{Reason: fmt.Sprintf("HostConfig.Store is a %T, which each process keeps for itself: a replayed request would be accepted by another process. Use a database or redis store", store)}
	case *cache.FailoverStore:
		return nil, &ConfigError{Reason: "HostConfig.Store is a failover store, whose members can't be checked: pass its shared store, or declare it with bridge.SharedStore"}
	default:
		if isRedisStore(store) {
			return store, nil
		}

		return nil, &ConfigError{Reason: fmt.Sprintf("HostConfig.Store is a %T, which the host can't tell is shared by all its processes: declare it with bridge.SharedStore", store)}
	}
}

// isRedisStore reports whether store is Laravel Go's Redis store (*redis.CacheStore), told by
// its type rather than by importing go.laravel.com/redis, which would put the Redis client in
// every app that uses the bridge.
func isRedisStore(store cache.Store) bool {
	typ := reflect.TypeOf(store)

	return typ.Kind() == reflect.Pointer && typ.Elem().PkgPath() == "go.laravel.com/redis" && typ.Elem().Name() == "CacheStore"
}

// useNonce records nonce as used for ttl, and reports whether it was new.
func (h *Host) useNonce(ctx context.Context, nonce string) (bool, error) {
	return h.store.CompareAndSwap(ctx, "bridge-host:nonce:"+h.cfg.Audience+":"+nonce, nil, []byte("1"), 2*h.cfg.MaxSkew+5*time.Second)
}

// An outcome is a call's answer as the host keeps it for an Idempotency-Key: the status and the
// JSON body, signed again for each request that replays it.
type outcome struct {
	Fingerprint string          `json:"fingerprint"`
	Status      int             `json:"status"`
	Body        json.RawMessage `json:"body"`
}

// idempotent runs run once per key: a repeat with the same fingerprint gets the first outcome
// (replayed), a repeat with another fingerprint is 422 idempotency_key_reused, and a repeat
// while the first runs is 409 idempotency_in_progress. Outcomes are kept when the call
// succeeded or the package failed (application_error), as PHP's bridge keeps them; refusals
// aren't, so the caller may fix the call and send it again. id scopes the key: the service, the
// method, the key, the user and the tenant.
func (h *Host) idempotent(ctx context.Context, id, fingerprint string, run func() (int, []byte)) (int, []byte, bool, *hostError) {
	sum := sha256.Sum256([]byte(id))
	key := "bridge-host:idempotency:" + h.cfg.Audience + ":" + hex.EncodeToString(sum[:])
	if stored, ok, err := h.storedOutcome(ctx, key); err != nil {
		return 0, nil, false, err
	} else if ok {
		return replay(stored, fingerprint)
	}

	running := key + ":running"
	acquired, err := h.store.CompareAndSwap(ctx, running, nil, []byte("1"), max(time.Minute, h.cfg.IdempotencyTTL))
	if err != nil {
		return 0, nil, false, h.storeFailed(err)
	}
	if !acquired {
		if stored, ok, err := h.storedOutcome(ctx, key); err != nil {
			return 0, nil, false, err
		} else if ok {
			return replay(stored, fingerprint)
		}

		return 0, nil, false, refusal(http.StatusConflict, "idempotency_in_progress", "A call with this Idempotency-Key is still running; retry later.")
	}
	defer func() { _ = h.store.Forget(context.WithoutCancel(ctx), running) }()

	status, body := run()
	if status == http.StatusOK || isApplicationError(body) {
		encoded, err := marshal(outcome{Fingerprint: fingerprint, Status: status, Body: body})
		if err == nil {
			if err := h.store.Put(context.WithoutCancel(ctx), key, encoded, h.cfg.IdempotencyTTL); err != nil {
				h.cfg.Logger.Error("bridge host: couldn't keep an Idempotency-Key outcome", "error", err.Error())
			}
		}
	}

	return status, body, false, nil
}

func (h *Host) storedOutcome(ctx context.Context, key string) (outcome, bool, *hostError) {
	raw, err := h.store.Get(ctx, key)
	if err != nil {
		return outcome{}, false, h.storeFailed(err)
	}
	if raw == nil {
		return outcome{}, false, nil
	}
	var stored outcome
	if err := json.Unmarshal(raw, &stored); err != nil {
		return outcome{}, false, h.storeFailed(err)
	}

	return stored, true, nil
}

func replay(stored outcome, fingerprint string) (int, []byte, bool, *hostError) {
	if stored.Fingerprint != fingerprint {
		return 0, nil, false, refusal(http.StatusUnprocessableEntity, "idempotency_key_reused", "This Idempotency-Key was used for a different request.")
	}

	return stored.Status, stored.Body, true, nil
}

func isApplicationError(body []byte) bool {
	var envelope struct {
		Error *struct {
			Code string `json:"code"`
		} `json:"error"`
	}

	return json.Unmarshal(body, &envelope) == nil && envelope.Error != nil && envelope.Error.Code == "application_error"
}

func (h *Host) storeFailed(err error) *hostError {
	traceID := NewNonce()
	h.cfg.Logger.Error("bridge host: the store failed", "trace_id", traceID, "error", err.Error())

	return &hostError{status: http.StatusInternalServerError, code: "internal_error", message: "The host's store failed; see its log for this trace_id.", traceID: traceID}
}
