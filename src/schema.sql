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
