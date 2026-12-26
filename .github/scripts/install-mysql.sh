#!/usr/bin/env bash
# Installs MySQL Community Server 8.4 from MySQL's own archive into an empty directory:
#   install-mysql.sh <directory>
# The release and its checksum are fixed here. The checksum is that of the file whose signature
# (<url>.asc, key BCA4 3417 C3B4 85DD 128E C6D4 B7B3 B788 A8D3 785C) was checked.
set -euo pipefail
: "${1:?the directory to install into}"
name=mysql-8.4.13-linux-glibc2.28-x86_64-minimal
sha256=5dfbb764f731df40ef9e4f5d69aed32bdac8ba1af20bd96b7d40a942d83d4ed2
mkdir -p "$1"
[[ -z $(ls -A "$1") ]]
archive=$(mktemp)
trap 'rm -f "$archive"' EXIT
curl --proto '=https' --tlsv1.2 -fsSL --retry 5 --retry-all-errors --max-time 300 \
    -o "$archive" "https://cdn.mysql.com/archives/mysql-8.4/$name.tar.xz"
echo "$sha256  $archive" | sha256sum --check --strict
tar -xJf "$archive" -C "$1" --strip-components=1 --no-same-owner
# Debian and Ubuntu renamed libaio's file. The archive is linked to the name it had before.
libraries=$(ldconfig -p)
if ! grep -q 'libaio\.so\.1 ' <<< "$libraries"; then
    renamed=$(awk '$1 == "libaio.so.1t64" { print $NF; exit }' <<< "$libraries")
    ln -s "${renamed:?install libaio1t64}" "$1/lib/private/libaio.so.1"
fi
for program in mysqld mysql mysql_tzinfo_to_sql; do
    if ldd "$1/bin/$program" | grep 'not found'; then exit 1; fi
done
"$1/bin/mysqld" --no-defaults --version
