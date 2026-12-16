CREATE TABLE IF NOT EXISTS plans (
 id INTEGER PRIMARY KEY, name TEXT UNIQUE NOT NULL, price INTEGER NOT NULL CHECK(price>=0),
 kind TEXT NOT NULL CHECK(kind IN ('prabayar','pascabayar'))
);
CREATE TABLE IF NOT EXISTS subscribers (
 id INTEGER PRIMARY KEY, name TEXT NOT NULL, plan_id INTEGER NOT NULL REFERENCES plans,
 due_day INTEGER NOT NULL CHECK(due_day BETWEEN 0 AND 31), active_until TEXT
);
CREATE TABLE IF NOT EXISTS catalog (
 id INTEGER PRIMARY KEY, name TEXT NOT NULL UNIQUE, kind TEXT NOT NULL CHECK(kind IN ('addon','layanan')),
 price INTEGER NOT NULL CHECK(price>0)
);
CREATE TABLE IF NOT EXISTS charges (
 id INTEGER PRIMARY KEY, subscriber INTEGER NOT NULL REFERENCES subscribers, name TEXT NOT NULL,
 amount INTEGER NOT NULL CHECK(amount>0), frequency TEXT NOT NULL CHECK(frequency IN ('bulanan','sekali')),
 consumed INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE IF NOT EXISTS bills (
 id INTEGER PRIMARY KEY, subscriber INTEGER NOT NULL REFERENCES subscribers, period TEXT NOT NULL,
 kind TEXT NOT NULL, start TEXT NOT NULL, end TEXT NOT NULL,
 discount INTEGER NOT NULL DEFAULT 0 CHECK(discount>=0), paid_at TEXT, request_key TEXT UNIQUE
);
CREATE UNIQUE INDEX IF NOT EXISTS monthly_subscriber_period ON bills(subscriber,period) WHERE request_key IS NULL;
CREATE TABLE IF NOT EXISTS lines (
 id INTEGER PRIMARY KEY, bill INTEGER NOT NULL REFERENCES bills, name TEXT NOT NULL,
 amount INTEGER NOT NULL CHECK(amount>=0)
);
CREATE INDEX IF NOT EXISTS lines_bill ON lines(bill);
CREATE TABLE IF NOT EXISTS portal_keys (
 subscriber INTEGER PRIMARY KEY REFERENCES subscribers, digest BLOB NOT NULL UNIQUE
);

CREATE TABLE IF NOT EXISTS preferences (
 id INTEGER PRIMARY KEY CHECK(id=1), company TEXT NOT NULL, theme TEXT NOT NULL,
 automatic INTEGER NOT NULL DEFAULT 0, reminders TEXT NOT NULL DEFAULT '5'
);
INSERT OR IGNORE INTO preferences(id,company,theme) VALUES(1,'Billing RT/RW','forest');
CREATE TABLE IF NOT EXISTS access (
 subscriber INTEGER PRIMARY KEY REFERENCES subscribers ON DELETE CASCADE,
 username TEXT UNIQUE, phone TEXT NOT NULL DEFAULT '', profile TEXT NOT NULL DEFAULT '',
 pool TEXT NOT NULL DEFAULT '', vip INTEGER NOT NULL DEFAULT 0, suspended INTEGER NOT NULL DEFAULT 0,
 device TEXT NOT NULL DEFAULT ''
);
CREATE TABLE IF NOT EXISTS receipts (
 reference TEXT PRIMARY KEY, bill INTEGER NOT NULL UNIQUE REFERENCES bills,
 amount INTEGER NOT NULL, received TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
);
CREATE TABLE IF NOT EXISTS qris (
 bill INTEGER PRIMARY KEY REFERENCES bills, amount INTEGER NOT NULL UNIQUE,
 expires INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS notices (
 subscriber INTEGER NOT NULL REFERENCES subscribers, due TEXT NOT NULL, days INTEGER NOT NULL,
 PRIMARY KEY(subscriber,due,days)
);
CREATE TABLE IF NOT EXISTS staff (
 id INTEGER PRIMARY KEY, name TEXT NOT NULL UNIQUE, role TEXT NOT NULL CHECK(role IN ('kasir','teknisi','agen')),
 digest BLOB NOT NULL UNIQUE, balance INTEGER NOT NULL DEFAULT 0 CHECK(balance>=0)
);
CREATE TABLE IF NOT EXISTS jobs (
 id INTEGER PRIMARY KEY, subscriber INTEGER NOT NULL REFERENCES subscribers, technician INTEGER NOT NULL REFERENCES staff,
 details TEXT NOT NULL, completed TEXT
);
CREATE TABLE IF NOT EXISTS vouchers (
 id INTEGER PRIMARY KEY, code TEXT NOT NULL UNIQUE, price INTEGER NOT NULL CHECK(price>0),
 agent INTEGER REFERENCES staff, sold TEXT, request TEXT UNIQUE
);

CREATE TABLE IF NOT EXISTS sessions (
 username TEXT NOT NULL, session BLOB NOT NULL, ip TEXT, updated INTEGER NOT NULL,
 PRIMARY KEY(username,session)
);

CREATE VIEW IF NOT EXISTS access_state AS
 SELECT a.subscriber,a.username,
 a.suspended OR (NOT a.vip AND (
    (s.active_until IS NOT NULL AND s.active_until<date('now','+7 hours'))
    OR EXISTS(SELECT 1 FROM bills b WHERE b.subscriber=a.subscriber
      AND b.request_key IS NULL AND b.paid_at IS NULL AND
      (CASE WHEN s.due_day=0 THEN b.end WHEN b.kind='prabayar' THEN b.start ELSE b.end END)<date('now','+7 hours'))
 )) AS isolated
 FROM access a JOIN subscribers s ON s.id=a.subscriber;
CREATE TABLE IF NOT EXISTS access_snapshot (
 subscriber INTEGER PRIMARY KEY REFERENCES subscribers ON DELETE CASCADE,
 username TEXT NOT NULL, isolated INTEGER NOT NULL, retry INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE IF NOT EXISTS onu (
 serial TEXT PRIMARY KEY, vendor TEXT NOT NULL, model TEXT NOT NULL,
 last_seen TEXT NOT NULL, measurements TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS provisioning (
 request TEXT PRIMARY KEY, subscriber INTEGER NOT NULL REFERENCES subscribers, serial TEXT NOT NULL,
 pon TEXT NOT NULL, profile TEXT NOT NULL, status TEXT NOT NULL DEFAULT 'pending'
);
CREATE TABLE IF NOT EXISTS incoming_wa (
 message_id TEXT PRIMARY KEY, received TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
);

CREATE TABLE IF NOT EXISTS administrator(id INTEGER PRIMARY KEY CHECK(id=1), user TEXT NOT NULL, hash TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS admin_sessions(digest BLOB PRIMARY KEY, expires INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS integration_config(name TEXT PRIMARY KEY,value TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS legacy_invoices(id INTEGER PRIMARY KEY, snapshot TEXT NOT NULL);
