package php

import (
	"context"
	"database/sql"
	"database/sql/driver"
	"errors"
	"slices"
	"strings"
	"sync"
	"sync/atomic"
	"time"

	"go.laravel.com/config"
	"go.laravel.com/db"
	"go.laravel.com/web"
)

// Whether a request has done anything yet that running it again would do twice.
//
// A request whose code stops where only PHP knows the answer (NotTranslatedHere) goes to PHP from
// the start, as it came, but only when this app has done nothing for it so far (HandsOver). What
// the code does is watched while it runs, not worked out before: everything with an effect says so
// first (Touch), and a request nothing is known of is never sent on.
//
//   - A statement counts when it isn't a plain SELECT (sqlKind): what isn't known to only read
//     counts as a write. The database's driver is wrapped (Watched), so no statement gets past.
//   - A write inside a transaction counts with its COMMIT. A transaction that was rolled back left
//     nothing behind; one whose end isn't known did.
//   - What a session is given is kept with the response, so it doesn't count: a request that goes
//     to PHP keeps nothing.

type traceKey struct{}

// trace is what is known of one request.
type trace struct {
	mu sync.Mutex
	// touched is the first thing it did that can't be taken back.
	touched string
	// stopped says its code stopped where only PHP knows the answer.
	stopped bool
	// open counts the transactions that wrote and haven't ended.
	open int
	// datesAgain are the Unmarked writes of the route that PHP may make again, and dated the tables of
	// those that were made.
	datesAgain []string
	dated      []datedTable
	// reads is how the route takes what it reads: DatesUntaken after its first effect, JSONFirst
	// before it.
	reads Reads
	// settled says HandsOver said yes. This app still saves its own session, which PHP doesn't know.
	settled bool
}

// datedTable is a table an Unmarked write updated, and where.
type datedTable struct {
	at    *watchedConnector
	table string
}

func traceOf(ctx context.Context) *trace {
	t, _ := ctx.Value(traceKey{}).(*trace)

	return t
}

// WatchRequest is the context of a request that is watched. datesAgain are the Unmarked writes that
// set what no code of its route reads. The others count as any write does. In reads,
// DatesUntaken is of what the route reads after its first effect, JSONFirst of what it reads before.
func WatchRequest(ctx context.Context, datesAgain []string, reads Reads) context.Context {
	return context.WithValue(ctx, traceKey{}, &trace{datesAgain: datesAgain, reads: reads})
}

func init() {
	// A stored date this app can't hold is as good as any other then: PHP reads such a column only
	// when the code asks for it. JSON this app can't use is found while PHP can still take the request.
	readsOf = func(ctx context.Context) Reads {
		t := traceOf(ctx)
		if t == nil {
			return Reads{}
		}
		t.mu.Lock()
		defer t.mu.Unlock()

		return Reads{
			DatesUntaken: t.reads.DatesUntaken && t.touched != "",
			JSONFirst:    t.reads.JSONFirst && t.touched == "",
		}
	}
}

// Touch says the request is about to do something that can't be taken back.
func Touch(ctx context.Context, what string) { traceOf(ctx).touch(what) }

func (t *trace) touch(what string) {
	if t == nil {
		return
	}
	t.mu.Lock()
	defer t.mu.Unlock()
	if t.touched == "" {
		t.touched = what
	}
}

func (t *trace) opened(by int) {
	if t == nil {
		return
	}
	t.mu.Lock()
	defer t.mu.Unlock()
	t.open += by
}

// Stopped says the request's code stopped where only PHP knows the answer.
func Stopped(ctx context.Context) {
	if t := traceOf(ctx); t != nil {
		t.mu.Lock()
		defer t.mu.Unlock()
		t.stopped = true
	}
}

// HandsOver reports whether PHP answers the request instead of res, from the start: its code
// stopped, and it did nothing.
func HandsOver(ctx context.Context, res *web.Response) bool {
	t := traceOf(ctx)
	if t == nil {
		return false
	}
	if guard, ok := errors.AsType[*Exception](res.Cause()); ok && guard.InstanceOf(NotTranslatedClass) {
		Stopped(ctx)
	}
	if !t.free() {
		return false
	}
	t.mu.Lock()
	dated := slices.Clone(t.dated)
	t.mu.Unlock()
	for _, d := range dated {
		if !d.at.onlyDates(ctx, d.table) {
			t.touch("a table with a trigger")
		}
	}
	free := t.free()
	t.mu.Lock()
	defer t.mu.Unlock()
	t.settled = free

	return free
}

// free reports whether the code stopped and did nothing.
func (t *trace) free() bool {
	t.mu.Lock()
	defer t.mu.Unlock()

	return t.stopped && t.touched == "" && t.open == 0
}

type unmarkedKey struct{}

// unmarked is an Unmarked write: its name, and its one statement once it was seen.
type unmarked struct {
	name string
	sent atomic.Pointer[string]
}

// Unmarked is the context of a write that updates the times of a row of its own and nothing else.
// name has the model and the columns. On a route whose code doesn't read them (WatchRequest) doing it
// twice leaves what doing it once does: the first statement with it doesn't count, when it is an
// UPDATE on the default connection outside a transaction. Any other does.
func Unmarked(ctx context.Context, name string) context.Context {
	return context.WithValue(ctx, unmarkedKey{}, &unmarked{name: name})
}

// Watched is a database driver whose statements are seen before they are sent.
type Watched struct {
	db.Driver
	// Default says its pools are where the queries without a connection's name go, as a tenant's
	// are; the app's own default connection says so by its name.
	Default bool
}

// CommitRejected is the driver's, which the framework asks for beside db.Driver.
func (d Watched) CommitRejected(err error) bool {
	driver, ok := d.Driver.(interface{ CommitRejected(err error) bool })

	return ok && driver.CommitRejected(err)
}

// Open opens the driver's pool, and one over it whose connections are the driver's, watched. The
// pool over it keeps the connections, so the driver's keeps none.
func (d Watched) Open(cfg db.Config) (*sql.DB, db.Dialect, error) {
	under, dialect, err := d.Driver.Open(cfg)
	if err != nil {
		return nil, dialect, err
	}
	// One connection and no more is a database in memory: it lives as long as that one.
	single := dialect == db.SQLite && under.Stats().MaxOpenConnections == 1
	under.SetMaxOpenConns(0)
	under.SetMaxIdleConns(-1)
	connector := &watchedConnector{pool: under, dialect: dialect, mysql: dialect == db.MySQL, named: d.Default || cfg.Name == "default"}
	pool := sql.OpenDB(connector)
	connector.over = pool
	cfg.Apply(pool)
	if single {
		pool.SetMaxOpenConns(1)
		pool.SetMaxIdleConns(1)
		pool.SetConnMaxIdleTime(0)
		pool.SetConnMaxLifetime(0)
	}

	return pool, dialect, nil
}

type watchedConnector struct {
	pool *sql.DB
	// over is the pool the app's queries go to, over this one.
	over    *sql.DB
	dialect db.Dialect
	// mysql says the dialect is MySQL's.
	mysql bool
	// named says it is the default connection.
	named bool
	// engines says, once asked, whether a rollback undoes a write to any table: 1 it does, 2 not.
	engines atomic.Int32
}

func (c *watchedConnector) Driver() driver.Driver { return c.pool.Driver() }

// Close closes the driver's pool, with the one over it.
func (c *watchedConnector) Close() error { return c.pool.Close() }

func (c *watchedConnector) Connect(ctx context.Context) (driver.Conn, error) {
	held, err := c.pool.Conn(ctx)
	if err != nil {
		return nil, err
	}
	conn := &watchedConn{connector: c, held: held}
	err = held.Raw(func(raw any) error {
		conn.raw = raw.(driver.Conn)

		return nil
	})
	if err != nil {
		_ = held.Close()
		return nil, err
	}

	return conn, nil
}

// rollsBack reports whether a rollback undoes a write to any table of the database. MySQL has
// engines without transactions.
func (c *watchedConnector) rollsBack(ctx context.Context) bool {
	if !c.mysql {
		return true
	}
	if known := c.engines.Load(); known != 0 {
		return known == 1
	}
	var others int
	err := c.pool.QueryRowContext(ctx, "select count(*) from information_schema.tables where table_schema = database() and engine is not null and engine <> 'InnoDB'").Scan(&others)
	if err != nil {
		return false
	}
	known := int32(1)
	if others > 0 {
		known = 2
	}
	c.engines.Store(known)

	return known == 1
}

// onlyDates reports whether an UPDATE of the table does nothing but that: it has no trigger, nor a
// rule of PostgreSQL's. MySQL shows a trigger only to a user with the privilege for it.
func (c *watchedConnector) onlyDates(ctx context.Context, table string) bool {
	known := func(r rune) bool {
		return r == '_' || r >= '0' && r <= '9' || r|0x20 >= 'a' && r|0x20 <= 'z'
	}
	if table == "" || strings.ContainsFunc(table, func(r rune) bool { return !known(r) }) {
		return false
	}
	query := "ON_PGSQL"
	switch c.dialect {
	case db.MySQL:
		query = "ON_MYSQL"
	case db.SQLite:
		query = "ON_SQLITE"
	}
	// It is no statement of the request's.
	ctx = context.WithValue(ctx, traceKey{}, (*trace)(nil))
	more := -1
	err := c.over.QueryRowContext(ctx, strings.ReplaceAll(query, "TABLE", table)).Scan(&more)

	return err == nil && more == 0
}

// updated is the table an UPDATE names, without its schema.
func updated(query string, mysql bool) string {
	words, ok := sqlWords(query, mysql)
	if !ok || len(words) < 2 {
		return ""
	}
	table := words[1].text
	for _, w := range words[2:] {
		if !w.dotted {
			break
		}
		table = w.text
	}

	return table
}

// watchedConn is the driver's connection. database/sql uses one at a time, for one caller.
type watchedConn struct {
	connector *watchedConnector
	held      *sql.Conn
	raw       driver.Conn
	tx        *watchedTx
}

// see looks at a statement before it is sent.
func (c *watchedConn) see(ctx context.Context, query string) {
	t := traceOf(ctx)
	if c.tx != nil {
		t = c.tx.trace
	}
	if t == nil {
		return
	}
	kind := sqlKind(query, c.connector.mysql)
	if kind == sqlReads || t.savesOwnSession(ctx, query) {
		return
	}
	if c.tx != nil {
		switch {
		case kind != sqlWrites || !c.connector.rollsBack(ctx):
			t.touch("a statement")
		case !c.tx.wrote:
			c.tx.wrote = true
			t.opened(1)
		}

		return
	}
	if kind == sqlWrites && c.connector.named && len(query) > 6 && strings.EqualFold(strings.TrimSpace(query)[:6], "update") {
		if w, ok := ctx.Value(unmarkedKey{}).(*unmarked); ok && slices.Contains(t.datesAgain, w.name) {
			// The one statement, or that one sent again.
			if w.sent.CompareAndSwap(nil, &query) || *w.sent.Load() == query {
				t.dates(datedTable{at: c.connector, table: updated(query, c.connector.mysql)})

				return
			}
		}
	}
	t.touch("a statement")
}

// dates keeps an Unmarked write that was made.
func (t *trace) dates(d datedTable) {
	t.mu.Lock()
	defer t.mu.Unlock()
	if !slices.Contains(t.dated, d) {
		t.dated = append(t.dated, d)
	}
}

// savesOwnSession is this app saving its own session for a request that goes to PHP.
func (t *trace) savesOwnSession(ctx context.Context, query string) bool {
	t.mu.Lock()
	settled := t.settled
	t.mu.Unlock()
	if !settled {
		return false
	}
	table := config.From(ctx).Session.Table

	return strings.Contains(query, table[strings.LastIndexByte(table, '.')+1:])
}

func (c *watchedConn) Close() error { return c.held.Close() }

func (c *watchedConn) Prepare(query string) (driver.Stmt, error) {
	return c.PrepareContext(context.Background(), query)
}

// PrepareContext has the statement seen each time it runs.
func (c *watchedConn) PrepareContext(ctx context.Context, query string) (driver.Stmt, error) {
	var stmt driver.Stmt
	var err error
	if raw, ok := c.raw.(driver.ConnPrepareContext); ok {
		stmt, err = raw.PrepareContext(ctx, query)
	} else {
		stmt, err = c.raw.Prepare(query)
	}
	if err != nil {
		return nil, err
	}

	return &watchedStmt{Stmt: stmt, conn: c, query: query}, nil
}

func (c *watchedConn) ExecContext(ctx context.Context, query string, args []driver.NamedValue) (driver.Result, error) {
	raw, ok := c.raw.(driver.ExecerContext)
	if !ok {
		return nil, driver.ErrSkip
	}
	c.see(ctx, query)

	return raw.ExecContext(ctx, query, args)
}

func (c *watchedConn) QueryContext(ctx context.Context, query string, args []driver.NamedValue) (driver.Rows, error) {
	raw, ok := c.raw.(driver.QueryerContext)
	if !ok {
		return nil, driver.ErrSkip
	}
	c.see(ctx, query)
	rows, err := raw.QueryContext(ctx, query, args)

	return c.connector.timed(rows), err
}

// typedRows are pgx's rows.
type typedRows interface {
	driver.RowsColumnTypeDatabaseTypeName
	driver.RowsColumnTypeLength
	driver.RowsColumnTypePrecisionScale
	driver.RowsColumnTypeScanType
}

// timed is rows whose infinite times a time can hold.
func (c *watchedConnector) timed(rows driver.Rows) driver.Rows {
	if typed, ok := rows.(typedRows); ok && c.dialect == db.Postgres {
		return &timedRows{typedRows: typed}
	}

	return rows
}

// timedRows are PostgreSQL's rows. pgx gives `infinity` in a time column as text, which no time.Time
// takes, so the query failed. It is a time PHP can't parse either: one readDBTime refuses, before
// or after all of them.
type timedRows struct{ typedRows }

func (r *timedRows) Next(dest []driver.Value) error {
	if err := r.typedRows.Next(dest); err != nil {
		return err
	}
	for i, v := range dest {
		text, ok := v.(string)
		if !ok || text != "infinity" && text != "-infinity" {
			continue
		}
		switch r.ColumnTypeDatabaseTypeName(i) {
		case "DATE", "TIMESTAMP", "TIMESTAMPTZ":
			year := 10000
			if text == "-infinity" {
				year = -1
			}
			dest[i] = time.Date(year, 1, 1, 0, 0, 0, 0, time.UTC)
		}
	}

	return nil
}

func (c *watchedConn) Begin() (driver.Tx, error) {
	return c.BeginTx(context.Background(), driver.TxOptions{})
}

func (c *watchedConn) BeginTx(ctx context.Context, opts driver.TxOptions) (driver.Tx, error) {
	var tx driver.Tx
	var err error
	if raw, ok := c.raw.(driver.ConnBeginTx); ok {
		tx, err = raw.BeginTx(ctx, opts)
	} else {
		tx, err = c.raw.Begin() //nolint:staticcheck // the driver has no other
	}
	if err != nil {
		return nil, err
	}
	c.tx = &watchedTx{raw: tx, conn: c, trace: traceOf(ctx)}

	return c.tx, nil
}

func (c *watchedConn) Ping(ctx context.Context) error {
	if raw, ok := c.raw.(driver.Pinger); ok {
		return raw.Ping(ctx)
	}

	return nil
}

func (c *watchedConn) ResetSession(ctx context.Context) error {
	if raw, ok := c.raw.(driver.SessionResetter); ok {
		return raw.ResetSession(ctx)
	}

	return nil
}

func (c *watchedConn) IsValid() bool {
	raw, ok := c.raw.(driver.Validator)

	return !ok || raw.IsValid()
}

func (c *watchedConn) CheckNamedValue(value *driver.NamedValue) error {
	if raw, ok := c.raw.(driver.NamedValueChecker); ok {
		return raw.CheckNamedValue(value)
	}

	return driver.ErrSkip
}

// watchedTx is a transaction: what it wrote counts when it commits.
type watchedTx struct {
	raw   driver.Tx
	conn  *watchedConn
	trace *trace
	wrote bool
}

func (tx *watchedTx) Commit() error {
	if tx.wrote {
		tx.trace.touch("a transaction")
	}
	tx.conn.tx = nil

	return tx.raw.Commit()
}

func (tx *watchedTx) Rollback() error {
	tx.conn.tx = nil
	err := tx.raw.Rollback()
	if err == nil && tx.wrote {
		tx.trace.opened(-1)
	}

	return err
}

type watchedStmt struct {
	driver.Stmt
	conn  *watchedConn
	query string
}

func (s *watchedStmt) ExecContext(ctx context.Context, args []driver.NamedValue) (driver.Result, error) {
	s.conn.see(ctx, s.query)
	if raw, ok := s.Stmt.(driver.StmtExecContext); ok {
		return raw.ExecContext(ctx, args)
	}

	return s.Stmt.Exec(unnamed(args)) //nolint:staticcheck // the driver has no other
}

func (s *watchedStmt) QueryContext(ctx context.Context, args []driver.NamedValue) (driver.Rows, error) {
	s.conn.see(ctx, s.query)
	if raw, ok := s.Stmt.(driver.StmtQueryContext); ok {
		rows, err := raw.QueryContext(ctx, args)

		return s.conn.connector.timed(rows), err
	}

	return s.Stmt.Query(unnamed(args)) //nolint:staticcheck // the driver has no other
}

func (s *watchedStmt) CheckNamedValue(value *driver.NamedValue) error {
	if raw, ok := s.Stmt.(driver.NamedValueChecker); ok {
		return raw.CheckNamedValue(value)
	}

	return s.conn.CheckNamedValue(value)
}

func unnamed(args []driver.NamedValue) []driver.Value {
	values := make([]driver.Value, len(args))
	for i, arg := range args {
		values[i] = arg.Value
	}

	return values
}

// sqlEffect is what a statement does.
type sqlEffect int

const (
	// sqlOther is anything but the two below, or not known.
	sqlOther sqlEffect = iota
	// sqlReads reads, and nothing else.
	sqlReads
	// sqlWrites writes rows or locks them: a rollback takes it back.
	sqlWrites
)

// sqlKnown are the functions that only compute, and the words a `(` may follow.
var sqlKnown = strings.Fields(`
SQL_KNOWN`)

// sqlWord is a word of a statement.
type sqlWord struct {
	text   string
	quoted bool
	// call says a `(` follows, and dotted that it follows a dot.
	call, dotted bool
}

func (w sqlWord) is(words ...string) bool {
	return !w.quoted && slices.ContainsFunc(words, func(word string) bool { return strings.EqualFold(word, w.text) })
}

// sqlWords are the words of a statement outside its texts; false where they can't be told.
func sqlWords(query string, mysql bool) ([]sqlWord, bool) {
	letter := func(c byte) bool { return c == '_' || c >= 0x80 || c|0x20 >= 'a' && c|0x20 <= 'z' }
	digit := func(c byte) bool { return c >= '0' && c <= '9' }
	at := func(i int) byte {
		if i >= 0 && i < len(query) {
			return query[i]
		}

		return 0
	}
	var out []sqlWord
	i, afterWord, dot := 0, false, false
	for i < len(query) {
		start, c := i, query[i]
		switch {
		case c == ' ' || c == '\t' || c == '\n' || c == '\r' || c == '\f' || c == '\v':
			i++
			continue
		case c == '\'' || c == '"' || c == '`':
			// E'..' and U&"..".
			if before := at(start - 1); letter(before) && before < 0x80 && before != '_' || digit(before) || before == '&' {
				return nil, false
			}
			for i++; ; i++ {
				if i >= len(query) {
					return nil, false
				}
				if query[i] == '\\' && mysql && c != '`' {
					i++
				} else if query[i] == c {
					if at(i+1) != c {
						break
					}
					i++
				}
			}
			i++
			if afterWord = c != '\''; afterWord {
				out = append(out, sqlWord{text: query[start+1 : i-1], quoted: true, dotted: dot})
			}
		case c == '-' && at(i+1) == '-', c == '/' && at(i+1) == '*', mysql && (c == '#' || c == '@'):
			return nil, false
		case c == ';':
			return out, strings.TrimSpace(query[i+1:]) == ""
		case c == '$':
			if i++; !digit(at(i)) {
				return nil, false
			}
			for digit(at(i)) {
				i++
			}
			afterWord = false
		case letter(c):
			for i < len(query) && (letter(query[i]) || digit(query[i])) {
				i++
			}
			out = append(out, sqlWord{text: query[start:i], dotted: dot})
			afterWord = true
		case digit(c):
			for i < len(query) && (letter(query[i]) && query[i] < 0x80 && query[i] != '_' || digit(query[i])) {
				i++
			}
			afterWord = false
		default:
			if c == '(' && afterWord {
				out[len(out)-1].call = true
			}
			i++
			dot, afterWord = c == '.' && afterWord, false
			continue
		}
		dot = false
	}

	return out, true
}

// sqlKind is what a statement does. Only what is known to read does that: a function that isn't in
// sqlKnown may do anything (nextval, pg_advisory_lock, GET_LOCK), and so may a statement that
// starts with another word.
func sqlKind(query string, mysql bool) sqlEffect {
	words, ok := sqlWords(query, mysql)
	if !ok || len(words) == 0 {
		return sqlOther
	}
	has := func(list ...string) bool {
		return slices.ContainsFunc(words, func(w sqlWord) bool { return !w.dotted && w.is(list...) })
	}
	first := words[0]
	reads, writes := first.is("select", "with"), first.is("insert", "update", "delete", "replace")
	if first.is("savepoint", "release") || first.is("rollback") && has("to") {
		return sqlReads
	}
	if !reads && !writes {
		return sqlOther
	}
	for i, w := range words {
		if !w.call {
			continue
		}
		// insert into "books" ("title").
		table := i
		for words[table].dotted && table > 0 {
			table--
		}
		columns := table > 0 && words[table-1].is("into")
		if !columns && (w.dotted || !w.is(sqlKnown...)) {
			return sqlOther
		}
	}
	if writes {
		return sqlWrites
	}
	changes := has("insert", "update", "delete", "merge")
	if has("call", "do", "execute", "procedure", "create", "alter", "drop", "truncate", "outfile", "dumpfile") ||
		!changes && has("into", "set") {
		return sqlOther
	}
	locks := slices.ContainsFunc(words, func(w sqlWord) bool {
		return !w.dotted && (w.is("for", "lock", "share") || w.is("replace") && !w.call)
	})
	if changes || locks {
		return sqlWrites
	}

	return sqlReads
}

// SentRememberCookie reports whether the visitor sent a remember-me cookie: a touch that saves PHP's session
// logs them in then, under another ID.
func SentRememberCookie(r *web.Request) bool {
	return strings.Contains(strings.Join(r.Header.Values("Cookie"), ";"), "remember_")
}
