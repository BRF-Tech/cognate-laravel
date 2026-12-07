package bridge

import (
	"context"
	"errors"
	"fmt"
	"net/http"
	"strings"
)

// Errors a hosted package (or its adapter) returns to give its callers a bridge code instead of
// a 500 (Cognate docs/bridge-peers.md, "Errors and exceptions across languages"). Anything else
// it returns, and any panic, is a 500 application_error with a trace ID and no message.
var (
	// ErrForbidden refuses the action: 403 forbidden, an AuthorizationException in PHP.
	ErrForbidden = errors.New("bridge: the call refused the action")
	// ErrModelNotFound says a model the call looked up doesn't exist: 404 model_not_found.
	ErrModelNotFound = errors.New("bridge: a model the call looked up does not exist")
	// ErrUnauthenticated says the call needs a user: 401 unauthenticated.
	ErrUnauthenticated = errors.New("bridge: the call needs a user")
)

// A ValidationError rejects the call's input: 422 validation_failed, with the messages per
// field in details.errors, a ValidationException in PHP.
type ValidationError struct {
	// Errors holds the messages, by field.
	Errors map[string][]string
}

func (e *ValidationError) Error() string {
	return fmt.Sprintf("bridge: the input was rejected (%d fields)", len(e.Errors))
}

// An HTTPError answers with a status and a message the app wrote for its callers (abort() in
// PHP): http_error.
type HTTPError struct {
	Status  int
	Message string
}

func (e *HTTPError) Error() string {
	return fmt.Sprintf("bridge: HTTP %d: %s", e.Status, e.Message)
}

// A PublicError is an error whose message its callers may see: 500 application_error with
// PublicMessage(), as Cognate\Bridge\PublicException in PHP.
type PublicError interface {
	error
	PublicMessage() string
}

// DeclaredError maps a package's sentinel error (matched with errors.Is) to a bridge code, as a
// manifest's errors[] declares it.
type DeclaredError struct {
	// Err is the sentinel.
	Err error
	// Code is validation_failed, http_error, model_not_found, forbidden, unauthenticated or
	// application_error.
	Code string
	// Status is the answer's status.
	Status int
	// Message is what the caller sees.
	Message string
	// Field is the field a validation_failed error is about.
	Field string
	// Exception is the PHP class callers see for an application_error; empty for the others,
	// whose classes are Laravel's own.
	Exception string
}

// exceptionChains are the PHP classes of the fixed bridge codes, each with its parents (nearest
// first) and its interfaces (sorted), as PHP 8.3+ and Laravel 12-13 declare them: the error
// answer's exception and exception_chain, so a caller's catch can match as PHP's would. The PHP
// end-to-end test checks them against the real classes.
var exceptionChains = map[string][]string{
	"validation_failed": {`Illuminate\Validation\ValidationException`, "Exception", "Stringable", "Throwable"},
	"http_error":        {`Symfony\Component\HttpKernel\Exception\HttpException`, "RuntimeException", "Exception", "Stringable", `Symfony\Component\HttpKernel\Exception\HttpExceptionInterface`, "Throwable"},
	"model_not_found":   {`Illuminate\Database\Eloquent\ModelNotFoundException`, `Illuminate\Database\RecordsNotFoundException`, "RuntimeException", "Exception", "Stringable", "Throwable"},
	"forbidden":         {`Illuminate\Auth\Access\AuthorizationException`, "Exception", "Stringable", "Throwable"},
	"unauthenticated":   {`Illuminate\Auth\AuthenticationException`, "Exception", "Stringable", "Throwable"},
}

// A hostError is an error answer: its status and the error part of the envelope. log, when
// set, is what the host's log gets (the answer never carries it).
type hostError struct {
	status  int
	code    string
	message string
	// exception and chain name the PHP class callers see; empty for the host's own refusals.
	exception string
	chain     []string
	traceID   string
	details   any
	log       string
}

func refusal(status int, code, message string) *hostError {
	return &hostError{status: status, code: code, message: message}
}

func (e *hostError) Error() string {
	return fmt.Sprintf("bridge host: %d %s: %s", e.status, e.code, e.message)
}

// wire is the error part of {"ok": false, "error": ...}: the bridge's envelope with
// exception_chain.
func (e *hostError) wire() map[string]any {
	wire := map[string]any{
		"code":            e.code,
		"message":         e.message,
		"exception":       nil,
		"exception_chain": []string{},
		"trace_id":        nil,
		"details":         e.details,
	}
	if e.exception != "" {
		wire["exception"] = e.exception
		wire["exception_chain"] = e.chain
	}
	if e.traceID != "" {
		wire["trace_id"] = e.traceID
	}

	return wire
}

// standard is an error of one of the fixed codes, with its PHP class and chain.
func standard(status int, code, message string, details any) *hostError {
	chain := exceptionChains[code]

	return &hostError{status: status, code: code, message: message, exception: chain[0], chain: chain, details: details}
}

// classify turns what an adapter returned into an error answer: a declared error first, then
// the bridge's own error types, then a public message, then a withheld 500.
func classify(err error, declared []DeclaredError) *hostError {
	for _, d := range declared {
		if d.Err == nil || !errors.Is(err, d.Err) {
			continue
		}
		switch d.Code {
		case "validation_failed":
			return standard(http.StatusUnprocessableEntity, d.Code, d.Message, map[string]any{"errors": map[string][]string{d.Field: {d.Message}}})
		case "application_error":
			e := &hostError{status: http.StatusInternalServerError, code: d.Code, message: d.Message, traceID: NewNonce(), log: err.Error()}
			if d.Exception != "" {
				e.exception, e.chain = d.Exception, []string{d.Exception}
			}

			return e
		default:
			if _, ok := exceptionChains[d.Code]; ok {
				return standard(d.Status, d.Code, d.Message, nil)
			}
		}
	}

	if validation, ok := errors.AsType[*ValidationError](err); ok {
		errs := validation.Errors
		if errs == nil {
			errs = map[string][]string{}
		}

		return standard(http.StatusUnprocessableEntity, "validation_failed", "The call rejected its input.", map[string]any{"errors": errs})
	}
	if httpErr, ok := errors.AsType[*HTTPError](err); ok {
		status := httpErr.Status
		if status < 400 || status > 599 {
			status = http.StatusInternalServerError
		}
		message := httpErr.Message
		if message == "" {
			message = "The call answered with an HTTP error."
		}

		return standard(status, "http_error", message, nil)
	}
	switch {
	case errors.Is(err, ErrForbidden):
		return standard(http.StatusForbidden, "forbidden", "The call refused the action.", nil)
	case errors.Is(err, ErrModelNotFound):
		return standard(http.StatusNotFound, "model_not_found", "A model the call looked up does not exist.", nil)
	case errors.Is(err, ErrUnauthenticated):
		return standard(http.StatusUnauthorized, "unauthenticated", "The call needs a user.", nil)
	case errors.Is(err, context.DeadlineExceeded):
		return deadlineExceeded()
	}

	message := "The package call failed; see the host's log for this trace_id."
	if public, ok := errors.AsType[PublicError](err); ok && strings.TrimSpace(public.PublicMessage()) != "" {
		message = public.PublicMessage()
	}

	return &hostError{status: http.StatusInternalServerError, code: "application_error", message: message, traceID: NewNonce(), log: err.Error()}
}

func deadlineExceeded() *hostError {
	return refusal(http.StatusGatewayTimeout, "deadline_exceeded", "The call didn't finish before its deadline.")
}

// A LoopError is a call the client refused before sending: the app it would call is already
// waiting on this call (its scope's chain), so the call could deadlock. It answers 508.
type LoopError struct {
	// Target is the app the call would have gone to.
	Target string
	// Chain is the apps already waiting, outermost first.
	Chain []string
}

func (e *LoopError) Error() string {
	return fmt.Sprintf("bridge: %s is already waiting on this call (%s): refused, a loop could deadlock", e.Target, strings.Join(e.Chain, " -> "))
}

// StatusCode is the status a Laravel Go app answers with when a handler fails with e.
func (e *LoopError) StatusCode() int { return http.StatusLoopDetected }
