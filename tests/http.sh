#!/usr/bin/env bash
set -euo pipefail
RUNNER_TEMP=$(mktemp -d)
cd "$RUNNER_TEMP"
export BILLING_PASSWORD=$(openssl rand -hex 24)
export BILLING_DB="$RUNNER_TEMP/billing.db"
"$1" &
pid=$!
trap 'kill "$pid" 2>/dev/null || true' EXIT
curl --retry 15 --retry-connrefused --retry-delay 1 -fsS http://localhost:3001/health
url=http://localhost:3001/admin
test "$(curl -s -o /dev/null -w '%{http_code}' "$url")" = 303
# Kredensial Basic yang benar sekalipun tidak menggantikan sesi admin.
test "$(curl -sS -u "admin:$BILLING_PASSWORD" -D basic.headers -o /dev/null -w '%{http_code}' "$url")" = 303
tr -d '\r' <basic.headers | grep -iq '^location: /admin/login
test "$(curl -s -o /dev/null -w '%{http_code}' -d 'user=admin&password=no' "$url/login")" = 401
curl -fsS -c ./session -d "user=admin&password=$BILLING_PASSWORD" "$url/login"
grep -Fq '#HttpOnly_' ./session
auth=(-b ./session)
curl -fsS "${auth[@]}" "$url" > ./admin.html
token=$(sed -n 's/.*name="token" value="\([^"]*\)".*/\1/p' ./admin.html)
test -n "$token"
post() {
  local status
  status=$(curl -sS "${auth[@]}" -o /dev/null -w '%{http_code}' -d "token=$token&$2" "$url/action/$1")
  test "$status" = 303
}
curl -fsS "${auth[@]}" -d "token=$token&current=$BILLING_PASSWORD&ROS_USER=simulator&OLT_TOKEN=mock-secret" "$url/integrations" | grep -q 'tersimpan'
curl -fsS "${auth[@]}" "$url/setup" -o setup
grep -q simulator setup
if grep -q mock-secret setup; then exit 1; fi
test "$(curl -sS "${auth[@]}" -o /dev/null -w '%{http_code}' -d "token=$token&current=$BILLING_PASSWORD&ISOLIR_LISTEN=127.0.0.1:3001" "$url/integrations")" = 400
post plan 'name=Fiber&amount=100000&kind=prabayar'
post customer 'name=Uji&id=1&day=15'
post charge 'name=Modem&id=1&amount=10000&kind=bulanan'
post generate 'id=1&period=2027-01'
post discount 'id=1&amount=5000'
post pay 'id=1'
curl -fsS "${auth[@]}" "$url/invoice/1" > ./invoice.html
grep -Fq '105000' ./invoice.html
grep -Fq 'Lunas' ./invoice.html
status=$(curl -sS "${auth[@]}" -o ./key -w '%{http_code}' -d "token=$token&id=1" "$url/portal-key")
test "$status" = 200
code=$(sed -n 's/.*<code>\([0-9a-f]*\)<\/code>.*/\1/p' ./key)
test "${#code}" = 32
customer=http://localhost:3001/customer
curl -fsS -c ./customer-session -d "code=$code" "$customer/login" >/dev/null
curl -fsS -b ./customer-session "$customer/invoice/1" | grep -Fq '105000'
post customer 'name=Lain&id=1&day=12'
post generate 'id=2&period=2027-01'
test "$(curl -s -o /dev/null -w '%{http_code}' -b ./customer-session "$customer/invoice/2")" = 404

post company 'name=MasNetwork&kind=forest&extra=5%2C7%2C14'
post access 'id=1&name=test-user&pool=pool-utama&phone=628123456789'
curl -fsS "${auth[@]}" "$url/manage" -o manage
grep -Fq 'pool-utama' manage
curl -fsS "${auth[@]}" "$url/customers.csv" -o customers.csv
grep -Fq 'test-user' customers.csv
post catalog 'name=Kabel&kind=addon&amount=1000'
post once "id=1&item=1&quantity=2&period=2027-01&request_key=$(cat /proc/sys/kernel/random/uuid)"
post voucher 'name=TEST123&amount=1000'
curl -fsS "${auth[@]}" -d "name=AG&role=agen&token=$token" "$url/team" -o agent
key=$(sed -n 's/.*<code>\([0-9a-f]*\)<\/code>.*/\1/p' agent)
test "${#key}" = 32
post credit 'id=1&amount=2000'
request=$(cat /proc/sys/kernel/random/uuid)
for attempt in 1 2; do
  curl -fsS -d "code=$key&id=1&request=$request" http://localhost:3001/staff -o voucher
  grep -Fq 'Saldo Rp 1000' voucher
  grep -Fq TEST123 voucher
done
curl -fsS -H "Authorization: Bearer $key" http://localhost:3001/api/v1/me -o api
grep -Fq '"balance":1000' api
echo "METRIC app_RSS_KiB=$(awk '/^VmRSS:/{print $2}' /proc/$pid/status) peak_RSS_KiB=$(awk '/^VmHWM:/{print $2}' /proc/$pid/status)"
kill "$pid"
wait "$pid" || true
old=$BILLING_PASSWORD
unset BILLING_PASSWORD
"$1" &
pid=$!
curl -fsS --retry 10 --retry-connrefused --retry-delay 1 http://localhost:3001/health >/dev/null
curl -fsS "${auth[@]}" "$url/invoice/1" -o restart
grep -Fq '105000' restart
grep -Fq 'Lunas' restart
curl -fsS "${auth[@]}" "$url/setup" -o setup-after-restart
grep -q simulator setup-after-restart
if grep -q mock-secret setup-after-restart; then exit 1; fi
echo "METRIC restart=ok"

token=$(curl -fsS "${auth[@]}" "$url" | sed -n 's/.*name="token" value="\([^"]*\)".*/\1/p')
new=$(openssl rand -hex 18)
curl -fsS "${auth[@]}" -d "token=$token&current=$old&new=$new" "$url/password"
test "$(curl -s "${auth[@]}" -o /dev/null -w '%{http_code}' "$url")" = 303
curl -fsS -c ./session -d "user=admin&password=$new" "$url/login"
curl -fsS "${auth[@]}" -d "token=$token" "$url/logout"
test "$(curl -s "${auth[@]}" -o /dev/null -w '%{http_code}' "$url")" = 303

echo "METRIC Basic redirected to admin login"
test "$(curl -s -o /dev/null -w '%{http_code}' -d 'user=admin&password=no' "$url/login")" = 401
curl -fsS -c ./session -d "user=admin&password=$BILLING_PASSWORD" "$url/login"
grep -Fq '#HttpOnly_' ./session
auth=(-b ./session)
curl -fsS "${auth[@]}" "$url" > ./admin.html
token=$(sed -n 's/.*name="token" value="\([^"]*\)".*/\1/p' ./admin.html)
test -n "$token"
post() {
  local status
  status=$(curl -sS "${auth[@]}" -o /dev/null -w '%{http_code}' -d "token=$token&$2" "$url/action/$1")
  test "$status" = 303
}
curl -fsS "${auth[@]}" -d "token=$token&current=$BILLING_PASSWORD&ROS_USER=simulator&OLT_TOKEN=mock-secret" "$url/integrations" | grep -q 'tersimpan'
curl -fsS "${auth[@]}" "$url/setup" -o setup
grep -q simulator setup
if grep -q mock-secret setup; then exit 1; fi
test "$(curl -sS "${auth[@]}" -o /dev/null -w '%{http_code}' -d "token=$token&current=$BILLING_PASSWORD&ISOLIR_LISTEN=127.0.0.1:3001" "$url/integrations")" = 400
post plan 'name=Fiber&amount=100000&kind=prabayar'
post customer 'name=Uji&id=1&day=15'
post charge 'name=Modem&id=1&amount=10000&kind=bulanan'
post generate 'id=1&period=2027-01'
post discount 'id=1&amount=5000'
post pay 'id=1'
curl -fsS "${auth[@]}" "$url/invoice/1" > ./invoice.html
grep -Fq '105000' ./invoice.html
grep -Fq 'Lunas' ./invoice.html
status=$(curl -sS "${auth[@]}" -o ./key -w '%{http_code}' -d "token=$token&id=1" "$url/portal-key")
test "$status" = 200
code=$(sed -n 's/.*<code>\([0-9a-f]*\)<\/code>.*/\1/p' ./key)
test "${#code}" = 32
customer=http://localhost:3001/customer
curl -fsS -c ./customer-session -d "code=$code" "$customer/login" >/dev/null
curl -fsS -b ./customer-session "$customer/invoice/1" | grep -Fq '105000'
post customer 'name=Lain&id=1&day=12'
post generate 'id=2&period=2027-01'
test "$(curl -s -o /dev/null -w '%{http_code}' -b ./customer-session "$customer/invoice/2")" = 404

post company 'name=MasNetwork&kind=forest&extra=5%2C7%2C14'
post access 'id=1&name=test-user&pool=pool-utama&phone=628123456789'
curl -fsS "${auth[@]}" "$url/manage" -o manage
grep -Fq 'pool-utama' manage
curl -fsS "${auth[@]}" "$url/customers.csv" -o customers.csv
grep -Fq 'test-user' customers.csv
post catalog 'name=Kabel&kind=addon&amount=1000'
post once "id=1&item=1&quantity=2&period=2027-01&request_key=$(cat /proc/sys/kernel/random/uuid)"
post voucher 'name=TEST123&amount=1000'
curl -fsS "${auth[@]}" -d "name=AG&role=agen&token=$token" "$url/team" -o agent
key=$(sed -n 's/.*<code>\([0-9a-f]*\)<\/code>.*/\1/p' agent)
test "${#key}" = 32
post credit 'id=1&amount=2000'
request=$(cat /proc/sys/kernel/random/uuid)
for attempt in 1 2; do
  curl -fsS -d "code=$key&id=1&request=$request" http://localhost:3001/staff -o voucher
  grep -Fq 'Saldo Rp 1000' voucher
  grep -Fq TEST123 voucher
done
curl -fsS -H "Authorization: Bearer $key" http://localhost:3001/api/v1/me -o api
grep -Fq '"balance":1000' api
echo "METRIC app_RSS_KiB=$(awk '/^VmRSS:/{print $2}' /proc/$pid/status) peak_RSS_KiB=$(awk '/^VmHWM:/{print $2}' /proc/$pid/status)"
kill "$pid"
wait "$pid" || true
old=$BILLING_PASSWORD
unset BILLING_PASSWORD
"$1" &
pid=$!
curl -fsS --retry 10 --retry-connrefused --retry-delay 1 http://localhost:3001/health >/dev/null
curl -fsS "${auth[@]}" "$url/invoice/1" -o restart
grep -Fq '105000' restart
grep -Fq 'Lunas' restart
curl -fsS "${auth[@]}" "$url/setup" -o setup-after-restart
grep -q simulator setup-after-restart
if grep -q mock-secret setup-after-restart; then exit 1; fi
echo "METRIC restart=ok"

token=$(curl -fsS "${auth[@]}" "$url" | sed -n 's/.*name="token" value="\([^"]*\)".*/\1/p')
new=$(openssl rand -hex 18)
curl -fsS "${auth[@]}" -d "token=$token&current=$old&new=$new" "$url/password"
test "$(curl -s "${auth[@]}" -o /dev/null -w '%{http_code}' "$url")" = 303
curl -fsS -c ./session -d "user=admin&password=$new" "$url/login"
curl -fsS "${auth[@]}" -d "token=$token" "$url/logout"
test "$(curl -s "${auth[@]}" -o /dev/null -w '%{http_code}' "$url")" = 303
