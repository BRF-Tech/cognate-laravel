
// look has PHP answer a request for the app's own route id when the route's code would stop at its
// input. The code hasn't started, and PHP gets the request as it came. So does it a multipart form,
// and a body over 1 MiB, which isn't read here.
func look(r *web.Request, id string, next web.Next) *web.Response {
	body, whole := front.Body(r.Request)
	media, _, _ := strings.Cut(r.Header.Get("Content-Type"), ";")
	if !whole || strings.HasPrefix(strings.ToLower(strings.TrimSpace(media)), "multipart/") {
		return toPHP(r, id)
	}
	req := r.Request.Clone(r.Context())
	req.Body, req.GetBody, req.ContentLength = io.NopCloser(bytes.NewReader(body)), nil, int64(len(body))
	probe := web.NewRequest(req).WithContext(r.Context())
	probe.SetLimits(r.Limits())
	if php.Stops(probe, func(r *web.Request) error { return asks(r, id) }) {
		return toPHP(r, id)
	}

	return next(r)
}

// toPHP has PHP answer the request: by itself, or behind the connector by sending it back.
func toPHP(r *web.Request, id string) *web.Response {
	if !php.BehindConnector() {
		return Client.AnswerRoute(r, id)
	}
	php.Answered(r)
	directive, signature, err := bridge.InputRerouteDirective(appKey, bridge.AudienceGo, php.CognateNonce(r))
	if err != nil {
		return web.Fail(php.HTTP(http.StatusInternalServerError, "the connector's reroute can't be signed: "+err.Error()))
	}
	res := web.NoContent()
	res.Status = bridge.RerouteStatus
	res.Header.Set(bridge.HeaderCognateDirective, directive)
	res.Header.Set(bridge.HeaderCognateDirectiveSignature, signature)

	return res
}

// named is the route the connector named, when this app looks at its requests and the connector
// holds this one, so that it can still go to PHP.
func named(r *web.Request) string {
	claim := r.Header.Values("X-Cognate-Route")
	if !php.BehindConnector() || len(claim) != 1 || !php.Replayable(r) {
		return ""
	}
	for _, route := range phpRoutes {
		if route.LookedAt && php.RouteHeader(route.ID) == claim[0] {
			return route.ID
		}
	}

	return ""
}
