
// unproven reports whether PHP hasn't said yet that it runs the version the code of the route id was
// written for (cargo cognate-go generate --php): PHP answers such a route until it does.
func unproven(r *web.Request, id string) bool {
	return slices.Contains(ofVersion, id) && (Client == nil || !phpVersion.Confirmed(r, Client))
}

// refused reports, behind the connector, whether a request for such a route can't be answered: the
// connector can't take it back, as its body is too large to hold.
func refused(r *web.Request) bool {
	claim := r.Header.Values("X-Cognate-Route")
	if !php.BehindConnector() || len(claim) != 1 {
		return false
	}

	return slices.ContainsFunc(ofVersion, func(id string) bool {
		return php.RouteHeader(id) == claim[0] && unproven(r, id)
	})
}
