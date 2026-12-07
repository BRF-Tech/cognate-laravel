package connector

import (
	"fmt"
	"net"
	"net/http"
	"net/netip"
	"regexp"
	"strings"

	"github.com/brf-tech/cognate-laravel/go/bridge"
)

// trust is which direct peers' forwarding headers count: the web server in front of the
// connector, and nobody else.
type trust struct {
	unix bool
	nets []netip.Prefix
}

// parseTrust reads COGNATE_CONNECTOR_TRUSTED_PROXIES: "unix" (a Unix-socket peer), addresses
// and CIDRs. "*" is refused: trusting everyone lets any client name its own address.
func parseTrust(entries []string) (*trust, error) {
	t := &trust{}
	for _, entry := range entries {
		entry = strings.TrimSpace(entry)
		switch {
		case entry == "":
		case entry == "unix":
			t.unix = true
		case strings.Contains(entry, "/"):
			prefix, err := netip.ParsePrefix(entry)
			if err != nil {
				return nil, &ConfigError{Reason: fmt.Sprintf("the trusted proxy %q isn't an address or a CIDR", entry)}
			}
			t.nets = append(t.nets, prefix.Masked())
		default:
			addr, err := netip.ParseAddr(entry)
			if err != nil {
				return nil, &ConfigError{Reason: fmt.Sprintf("the trusted proxy %q isn't an address or a CIDR", entry)}
			}
			t.nets = append(t.nets, netip.PrefixFrom(addr.Unmap(), addr.Unmap().BitLen()))
		}
	}

	return t, nil
}

func (t *trust) contains(addr netip.Addr) bool {
	addr = addr.Unmap()
	for _, prefix := range t.nets {
		if prefix.Contains(addr) {
			return true
		}
	}

	return false
}

// peer is the direct peer: its address, or unix for a Unix-socket peer.
type peer struct {
	addr netip.Addr
	unix bool
}

func peerOf(r *http.Request) peer {
	host, _, err := net.SplitHostPort(r.RemoteAddr)
	if err != nil {
		host = r.RemoteAddr
	}
	addr, err := netip.ParseAddr(strings.Trim(host, "[]"))
	if err != nil {
		return peer{unix: true}
	}

	return peer{addr: addr.Unmap()}
}

// loopback reports whether the peer is on this host: loopback or a Unix socket.
func (p peer) loopback() bool {
	return p.unix || p.addr.IsLoopback()
}

// validHost is the host the PHP side accepts in the envelope: a host name or a bracketed IPv6
// address, with an optional port.
var validHost = regexp.MustCompile(`^(?:[A-Za-z0-9](?:[A-Za-z0-9-]{0,61}[A-Za-z0-9])?(?:\.[A-Za-z0-9](?:[A-Za-z0-9-]{0,61}[A-Za-z0-9])?)*|\[[0-9A-Fa-f:.]+\])(?::[0-9]{1,5})?$`)

// clientOf is who sent a request: from the forwarding headers when the peer is a trusted proxy
// (the nearest X-Forwarded-For entry that isn't one, the last X-Forwarded-Proto and
// X-Forwarded-Host values), from the connection otherwise.
func (t *trust) clientOf(r *http.Request) (bridge.ClientInfo, error) {
	p := peerOf(r)
	trusted := (p.unix && t.unix) || (!p.unix && t.contains(p.addr))
	ip := p.addr
	if p.unix {
		ip = netip.MustParseAddr("127.0.0.1")
	}
	client := bridge.ClientInfo{Secure: r.TLS != nil, Host: r.Host}
	if trusted {
		forwarded := listValues(r.Header, "X-Forwarded-For")
		for i := len(forwarded) - 1; i >= 0; i-- {
			addr, ok := forwardedAddr(forwarded[i])
			if !ok {
				return client, fmt.Errorf("X-Forwarded-For holds %q, which isn't an address", forwarded[i])
			}
			ip = addr
			if !t.contains(addr) {
				break
			}
		}
		if proto := listValues(r.Header, "X-Forwarded-Proto"); len(proto) > 0 {
			client.Secure = strings.EqualFold(proto[len(proto)-1], "https")
		}
		if host := listValues(r.Header, "X-Forwarded-Host"); len(host) > 0 {
			client.Host = host[len(host)-1]
		}
	}
	client.IP = ip.String()
	if !validHost.MatchString(client.Host) {
		return client, fmt.Errorf("the host %q isn't a host name", client.Host)
	}

	return client, nil
}

// listValues is a header's comma-separated values, every line of it, trimmed.
func listValues(header http.Header, name string) []string {
	var out []string
	for _, line := range header.Values(name) {
		for item := range strings.SplitSeq(line, ",") {
			if item = strings.TrimSpace(item); item != "" {
				out = append(out, item)
			}
		}
	}

	return out
}

// forwardedAddr reads an X-Forwarded-For entry, with or without a port.
func forwardedAddr(entry string) (netip.Addr, bool) {
	if addr, err := netip.ParseAddr(strings.Trim(entry, "[]")); err == nil {
		return addr.Unmap(), true
	}
	if addrPort, err := netip.ParseAddrPort(entry); err == nil {
		return addrPort.Addr().Unmap(), true
	}

	return netip.Addr{}, false
}

// ConfigError is a connector setting that can't be used.
type ConfigError struct {
	Reason string
}

func (e *ConfigError) Error() string {
	return "the connector's configuration: " + e.Reason
}
