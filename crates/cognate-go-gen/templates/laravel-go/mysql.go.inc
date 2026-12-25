// databaseURL accepts only the MySQL connection this schema was generated for.
func databaseURL(env *config.Env) string {
	for _, key := range []string{"DB_URL", "DB_SOCKET", "DB_READ_HOSTS", "DB_WRITE_URL", "MYSQL_ATTR_SSL_CA"} {
		if env.String(key) != "" {
			panic("unsupported MySQL setting: " + key)
		}
	}
	if env.String("DB_CONNECTION", "mysql") != "mysql" {
		panic("expected DB_CONNECTION=mysql")
	}
	if env.String("DB_CHARSET", "utf8mb4") != "utf8mb4" {
		panic("unsupported MySQL DB_CHARSET")
	}
	if raw := env.String("DATABASE_URL"); raw != "" {
		u, err := url.Parse(raw)
		if err != nil || u.Scheme != "mysql" || u.Host == "" || len(u.Path) < 2 || u.RawQuery != "" || u.Fragment != "" {
			panic("unsupported MySQL DATABASE_URL")
		}
		// PDO reports changed rows. The driver defaults to matched rows.
		u.RawQuery = "clientFoundRows=false"
		return u.String()
	}
	name := env.String("DB_DATABASE")
	if name == "" {
		panic("MySQL requires DB_DATABASE")
	}
	u := url.URL{
		Scheme:   "mysql",
		User:     url.UserPassword(env.String("DB_USERNAME", "root"), env.String("DB_PASSWORD")),
		Host:     net.JoinHostPort(env.String("DB_HOST", "127.0.0.1"), env.String("DB_PORT", "3306")),
		Path:     "/" + name,
		RawQuery: "clientFoundRows=false",
	}
	return u.String()
}

// Laravel Go 0.5.0, db/mysql/mysql.go:56 sets UTC. Config.Init runs on each
// physical connection afterwards, including replacements (db/db.go:254).
func mysqlSession(zone, collation string) string {
	if zone == "" {
		zone = "DEFAULT"
	} else {
		for _, c := range zone {
			if !('a' <= c && c <= 'z' || 'A' <= c && c <= 'Z' || '0' <= c && c <= '9' || strings.ContainsRune("+-:/_", c)) {
				panic("unsupported MySQL timezone")
			}
		}
		zone = "'" + zone + "'"
	}
	switch collation {
	case "utf8mb4_unicode_ci", "utf8mb4_0900_ai_ci", "utf8mb4_general_ci", "utf8mb4_bin":
	default:
		panic("unsupported MySQL collation")
	}
	return fmt.Sprintf("SET SESSION time_zone = %s, SESSION character_set_client = 'utf8mb4', SESSION character_set_results = 'utf8mb4', SESSION collation_connection = '%s', SESSION sql_mode = 'ONLY_FULL_GROUP_BY,STRICT_TRANS_TABLES,NO_ZERO_IN_DATE,NO_ZERO_DATE,ERROR_FOR_DIVISION_BY_ZERO,NO_ENGINE_SUBSTITUTION'", zone, collation)
}
