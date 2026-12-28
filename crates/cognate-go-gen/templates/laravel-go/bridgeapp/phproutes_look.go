
// look has PHP answer a request for the app's own route id when the route's code would stop at its
// input. The code hasn't started, and PHP gets the request as it came. So does it a multipart form,
// and a body over 1 MiB, which isn't read here.
func look(r *web.Request, id string, next web.Next) *web.Response {
	body, whole := front.Body(r.Request)
	media, _, _ := strings.Cut(r.Header.Get("Content-Type"), ";")
	if !whole || strings.HasPrefix(strings.ToLower(strings.TrimSpace(media)), "multipart/") {
		return Client.AnswerRoute(r, id)
	}
	req := r.Request.Clone(r.Context())
	req.Body, req.GetBody, req.ContentLength = io.NopCloser(bytes.NewReader(body)), nil, int64(len(body))
	probe := web.NewRequest(req).WithContext(r.Context())
	probe.SetLimits(r.Limits())
	if php.Stops(probe, func(r *web.Request) error { return asks(r, id) }) {
		return Client.AnswerRoute(r, id)
	}

	return next(r)
}
