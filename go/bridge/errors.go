package bridge

import (
	"encoding/json"
	"errors"
	"fmt"
	"net/http"
	"time"
)

// A PhpError is an error answer from the PHP app: the call reached PHP, which refused it (such
// as invalid_arguments or not_exposed) or whose method threw (application_error). Its fields
// are PHP's error envelope (Cognate docs/bridge.md, "Responses") and the answer's status.
//
// When a Laravel Go handler returns it with web.Fail, it renders without PHP's message: as 500
// when the PHP method threw (application_error), as the other errors of this package do as 502
// Bad Gateway. Map it to another status where the app wants PHP's.
type PhpError struct {
	// Status is the HTTP status of PHP's answer.
	Status int `json:"-"`
	// Code is a stable code, such as "invalid_arguments", "not_exposed" or
	// "application_error".
	Code string `json:"code"`
	// Message is for developers. For application_error, it is generic unless the exception
	// implements Cognate\Bridge\PublicException.
	Message string `json:"message"`
	// Exception is the exception class, for application_error.
	Exception string `json:"exception"`
	// ExceptionChain is the exception class, its parents and its interfaces, when the host
	// sends them (a Go or Rust package host does), so a caller's catch can match as PHP's would.
	ExceptionChain []string `json:"exception_chain"`
	// TraceID is the ID under which PHP logged the exception (cognate_trace_id).
	TraceID string `json:"trace_id"`
	// Details holds more, such as the validation errors of validation_failed.
	Details json.RawMessage `json:"details"`
}

func (e *PhpError) Error() string {
	text := fmt.Sprintf("bridge: the PHP app answered %d `%s`", e.Status, e.Code)
	if e.Message != "" {
		text += ": " + e.Message
	}
	if e.Exception != "" {
		text += " (" + e.Exception + ")"
	}
	if e.TraceID != "" {
		text += " [trace " + e.TraceID + "]"
	}

	return text
}

// StatusCode is the status a Laravel Go app answers with when a handler fails with e: 500 when
// the PHP method threw (application_error, as if it had thrown in the Go app; Cognate
// docs/bridge-peers.md, decision 3), and 502 for every other answer.
func (e *PhpError) StatusCode() int {
	if e.Code == "application_error" {
		return http.StatusInternalServerError
	}

	return http.StatusBadGateway
}

// A TransportError means the PHP app couldn't be reached, or the connection failed during
// the request.
type TransportError struct {
	Err error
}

func (e *TransportError) Error() string {
	return "bridge: the PHP app couldn't be reached: " + e.Err.Error()
}

func (e *TransportError) Unwrap() error { return e.Err }

// StatusCode is the status a Laravel Go app answers with when a handler fails with e.
func (e *TransportError) StatusCode() int { return http.StatusBadGateway }

// A TimeoutError means no answer arrived in time. Queued is true when the call waited for a
// free slot (COGNATE_BRIDGE_MAX_CONCURRENCY) and never left the client.
type TimeoutError struct {
	After  time.Duration
	Queued bool
}

func (e *TimeoutError) Error() string {
	if e.Queued {
		return fmt.Sprintf("bridge: no free bridge connection within %s (raise COGNATE_BRIDGE_MAX_CONCURRENCY?)", e.After)
	}

	return fmt.Sprintf("bridge: the PHP app didn't answer within %s", e.After)
}

// StatusCode is the status a Laravel Go app answers with when a handler fails with e.
func (e *TimeoutError) StatusCode() int { return http.StatusBadGateway }

// An InvalidResponseError means an answer arrived that isn't a valid bridge answer: a missing
// or wrong signature, a body that isn't the bridge's JSON, or one over the size limit.
type InvalidResponseError struct {
	Reason string
}

func (e *InvalidResponseError) Error() string {
	return "bridge: invalid bridge response: " + e.Reason
}

// StatusCode is the status a Laravel Go app answers with when a handler fails with e.
func (e *InvalidResponseError) StatusCode() int { return http.StatusBadGateway }

// A ConfigError means the bridge is misconfigured, such as a missing APP_KEY or an invalid
// COGNATE_BRIDGE_URL.
type ConfigError struct {
	Reason string
}

func (e *ConfigError) Error() string {
	return "bridge: misconfigured: " + e.Reason
}

// StatusCode is the status a Laravel Go app answers with when a handler fails with e.
func (e *ConfigError) StatusCode() int { return http.StatusBadGateway }

// A RefusedError means the client refused to forward a request before sending anything to
// PHP: a path outside the forwarded prefixes (404), a dot segment (400), a body over the limit
// (413). The route answers with Status.
type RefusedError struct {
	Status int
	Reason string
}

func (e *RefusedError) Error() string {
	return fmt.Sprintf("bridge: the request wasn't forwarded (%d): %s", e.Status, e.Reason)
}

// StatusCode is the status the route answers with.
func (e *RefusedError) StatusCode() int { return e.Status }

// IsTransient reports whether repeating the call might succeed: the call may not have reached
// PHP (a transport error, a timeout that wasn't spent in the client's queue), PHP was
// unavailable (503), or PHP saw the same signed request twice (nonce_reused: net/http resends
// a body-less request on a failed reused connection with its nonce; a new attempt signs
// anew). The client repeats only idempotent calls, and calls with an Idempotency-Key, on
// these errors.
func IsTransient(err error) bool {
	if _, ok := errors.AsType[*TransportError](err); ok {
		return true
	}
	if timeout, ok := errors.AsType[*TimeoutError](err); ok {
		return !timeout.Queued
	}
	if php, ok := errors.AsType[*PhpError](err); ok {
		return php.Status == http.StatusServiceUnavailable || php.Code == "nonce_reused"
	}

	return false
}

// Code returns PHP's error code when err is PHP's error answer, and "" otherwise.
func Code(err error) string {
	if php, ok := errors.AsType[*PhpError](err); ok {
		return php.Code
	}

	return ""
}

// Status returns the status of PHP's error answer when err is one, and 0 otherwise.
func Status(err error) int {
	if php, ok := errors.AsType[*PhpError](err); ok {
		return php.Status
	}

	return 0
}
