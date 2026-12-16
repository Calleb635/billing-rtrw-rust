"""Test a transactionally consistent synthetic snapshot without touching live files."""
import os
import sqlite3
import subprocess
import sys
import tempfile
import uuid
from pathlib import Path

exe = sys.argv[1]
with tempfile.TemporaryDirectory() as folder:
    os.chdir(folder)
    os.environ.update(BILLING_PASSWORD=uuid.uuid4().hex, BILLING_DB="rust.db")
    with sqlite3.connect("snapshot.db") as source:
        source.executescript("""
        CREATE TABLE packages(id,name,price,billing_type,duration_days);
        CREATE TABLE customers(id,name,package_id,expired_at,phone,pppoe_username,status);
        CREATE TABLE invoices(id,customer_id,period_year,period_month,amount,status,paid_at,billing_kind);
        CREATE TABLE billing_catalog(id,name,kind,price);
        CREATE TABLE customer_custom_charges(customer_id,name,quantity,price,frequency);
        CREATE TABLE customer_billing_items(customer_id,item_id);
        INSERT INTO packages VALUES(1,'Fiber',100000,'prepaid',NULL);
        INSERT INTO customers VALUES(5,'Test',1,'2027-02-15','6281','alpha','active');
        INSERT INTO invoices VALUES(8,5,2027,1,90000,'paid','2027-01-16','monthly');
        INSERT INTO billing_catalog VALUES(4,'Sewa','addon',12000);
        INSERT INTO customer_billing_items VALUES(5,4);
        INSERT INTO customer_custom_charges VALUES(5,'Kabel',2,3500,'once');
        """)
    snapshot = Path("snapshot.db").read_bytes()
    subprocess.run([exe, "import-node", "snapshot.db"], check=True)
    assert Path("snapshot.db").read_bytes() == snapshot
    assert subprocess.run([exe, "import-node", "snapshot.db"]).returncode != 0
    with sqlite3.connect("rust.db") as target:
        assert target.execute("SELECT active_until,due_day FROM subscribers").fetchone()==("2027-02-15",15)
        assert target.execute("SELECT sum(amount) FROM charges").fetchone()==(19000,)
        assert target.execute("SELECT sum(amount) FROM lines").fetchone()==(90000,)
        assert target.execute("SELECT count(*) FROM bills WHERE paid_at IS NOT NULL").fetchone()==(1,)
        assert not target.execute("PRAGMA foreign_key_check").fetchall()
    Path("test.csv").write_text("name,plan,day,phone,username\nBeta,Fiber,15,6282,beta\nInvalid,MissingPlan,3,6283,unknown\n")
    assert subprocess.run([exe,"import-csv","test.csv"]).returncode!=0
    with sqlite3.connect("rust.db") as target:
        assert target.execute("SELECT count(*) FROM subscribers").fetchone()==(1,)
    print("METRIC import snapshot, expiry, charges and rollback OK")

    with sqlite3.connect("snapshot.db") as db:
        db.executescript("""
        ALTER TABLE invoices ADD COLUMN line_items TEXT;
        ALTER TABLE invoices ADD COLUMN usage_period TEXT;
        ALTER TABLE invoices ADD COLUMN package_billing_type TEXT;
        UPDATE invoices SET line_items='[{"name":"Paket","amount":100000},{"name":"Modem","amount":10000},{"name":"Diskon","kind":"admin_discount","amount":-20000}]', usage_period='15 Desember 2026 – 15 Januari 2027', package_billing_type='postpaid';
        INSERT INTO invoices VALUES(9,5,2027,1,9000,'unpaid',NULL,'one_time','[{"name":"Kabel","amount":9000}]',NULL,NULL);
        """)
    os.environ["BILLING_DB"]="details.db"
    subprocess.run([exe,"import-node","snapshot.db"],check=True)
    with sqlite3.connect("details.db") as db:
        assert db.execute("SELECT kind,discount,paid_at FROM bills WHERE id=8").fetchone()==("pascabayar",20000,"2027-01-16")
        assert db.execute("SELECT sum(amount) FROM lines WHERE bill=8").fetchone()==(110000,)
        assert db.execute("SELECT name FROM lines WHERE bill=9").fetchone()==("Kabel",)
        assert db.execute("SELECT start,end FROM bills WHERE id=8").fetchone()==("2026-12-15","2027-01-15")
        assert "15 Desember" in db.execute("SELECT snapshot FROM legacy_invoices WHERE id=8").fetchone()[0]
    with sqlite3.connect("snapshot.db") as db:
        db.execute("UPDATE invoices SET amount=1 WHERE id=9")
    os.environ["BILLING_DB"]="rollback.db"
    assert subprocess.run([exe,"import-node","snapshot.db"]).returncode!=0
    with sqlite3.connect("rollback.db") as db:
        assert db.execute("SELECT count(*) FROM bills").fetchone()==(0,)
    print("METRIC invoice details, discounts and inconsistent total rollback OK")
