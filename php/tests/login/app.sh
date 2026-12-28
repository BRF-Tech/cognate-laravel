#!/usr/bin/env bash
# php/tests/fixtures/lodge-app and its facts, without the two middleware that are translated only with PHP's
# session: one route of a session that is PHP's makes the app share PHP's session, and then the login is PHP's too.
# Needs php and composer. usage: app.sh <directory>, for its app/ and facts.json
set -euo pipefail
work=${1:?a directory}
repo="$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)"
cp -R "$repo/php/tests/fixtures/lodge-app" "$work/app"
rm -f -- "$work/app/bootstrap/cache/"*.php
mkdir -p "$work/app/storage/"{app,logs,framework/{cache/data,sessions,views}}
sed -i '/authenticateSessions/d' "$work/app/bootstrap/app.php"
sed -i "/'verified'/d" "$work/app/routes/web.php"
export COMPOSER_ALLOW_SUPERUSER=1 COMPOSER_NO_INTERACTION=1
(cd "$work/app" && composer install --no-progress --prefer-dist --no-scripts)
php "$repo/php/bin/cognate-facts" "$work/app" --out "$work/facts.json" > "$work/facts.log" 2>&1 || { tail -n 25 "$work/facts.log"; exit 1; }
