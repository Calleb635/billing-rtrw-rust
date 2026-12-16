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
