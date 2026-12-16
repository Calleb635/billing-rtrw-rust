"""Loopback-only device doubles for the release binary."""
import binascii
import base64
import hashlib
import hmac
import http.server as http_server
import json
import os
import re
import socket
import socketserver
import sqlite3
import struct
import subprocess
import sys
import tempfile
import threading
import time
import urllib.parse
import urllib.request
import uuid

calls = []
secret = b"fixture-radius-shared-secret"
url = "http://127.0.0.1:3001"


def basic(user, password):
    return "Basic " + base64.b64encode(f"{user}:{password}".encode()).decode()


class Gateway(http_server.BaseHTTPRequestHandler):
    def do_POST(self):
        payload = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        calls.append((self.path, payload))
        self.send_response(200)
        self.end_headers()
        self.wfile.write(b'{"success":true}')

    def do_GET(self):
        self.send_response(200)
        self.end_headers()
        self.wfile.write(b'[{"_id":"ONU-42"}]')


class Router(socketserver.StreamRequestHandler):
    def handle(self):
        while True:
            words = []
            while True:
                size = self.rfile.read(1)
                if not size:
                    return
                if size == b"\0":
                    break
                words.append(self.rfile.read(size[0]).decode())
            calls.append((words[0], words[1:]))
            if words[0] == "/ppp/active/print":
                for name in ["test-user", "other"]:
                    self.reply("!re", "=name=" + name, "=.id=*" + name)
            if words[0] == "/ppp/profile/print":
                self.reply("!re", "=name=Fiber", "=remote-address=pool-utama")
            self.reply("!done")

    def reply(self, *words):
        for word in words:
            self.wfile.write(bytes([len(word)]) + word.encode())
        self.wfile.write(b"\0")


def http(path, data=None, headers=None):
    req = urllib.request.Request(url + path, data=data, headers=headers or {})
    with urllib.request.urlopen(req, timeout=10) as response:
        return response.read().decode()


def radius(pool):
    auth = os.urandom(16)
    key = hashlib.md5(secret + auth).digest()
    hidden = bytes(x ^ y for x, y in zip(key, b"fixture".ljust(16, b"\0")))
    attrs = bytes([1, 11]) + b"test-user" + bytes([2, 18]) + hidden + bytes([80, 18])
    packet = struct.pack("!BBH", 1, 7, 36 + len(attrs)) + auth + attrs
    mac = hmac.digest(secret, packet + bytes(16), "md5")
    with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as udp:
        udp.settimeout(4)
        udp.sendto(packet + mac, ("127.0.0.1", 1812))
        reply = udp.recv(4096)
    assert reply[0] == 2 and reply[1] == 7
    assert reply[4:20] == hashlib.md5(reply[:4] + auth + reply[20:] + secret).digest()
    assert bytes([88, len(pool)+2]) + pool in reply
    assert reply[22:38] == hmac.digest(secret, reply[:4]+auth+reply[20:22]+bytes(16)+reply[38:], "md5")


def exercise():
    import http.cookiejar
    jar = http.cookiejar.CookieJar()
    opener = urllib.request.build_opener(urllib.request.HTTPCookieProcessor(jar))
    with opener.open(url+"/admin/login", urllib.parse.urlencode(dict(user="admin",password=os.environ["BILLING_PASSWORD"])).encode()) as response:
        assert response.geturl()==url+"/admin"
    admin={"Cookie":"; ".join(c.name+"="+c.value for c in jar)}
    token = re.search('name="token" value="([^"]+)"', http("/admin", headers=admin))[1]

    def post(path, **fields):
        return http("/admin/" + path, urllib.parse.urlencode(dict(token=token, **fields)).encode(), admin)

    assert "SN-TEST" in post("network/hsgq")
    post("action/plan", name="Fiber", kind="prabayar", amount=100000)
    post("action/customer", name="A", id=1, day=15)
    access = dict(id=1, name="test-user", pool="pool-utama", device="ONU-42", phone="6281000")
    post("action/access", **access)
    radius(b"pool-utama")
    post("action/access", **access, flag=1)
    radius(b"pool-isolir")
    attributes=bytes([1,11])+b"test-user"+bytes([40,6])+struct.pack("!I",1)+bytes([44,4])+b"42"+bytes([8,6,127,0,0,1])
    start=struct.pack("!BBH",4,10,20+len(attributes))
    sign=hashlib.md5(start+bytes(16)+attributes+secret).digest()
    with socket.socket(socket.AF_INET,socket.SOCK_DGRAM) as udp:
        udp.settimeout(4)
        udp.sendto(start+sign+attributes,("127.0.0.1",1813))
        assert udp.recv(4096)[0]==5
    with urllib.request.urlopen("http://127.0.0.1:3002/") as response:
        assert "A · Rp 0" in response.read().decode()
    post("action/access", **access)
    radius(b"pool-utama")
    assert "pool-utama" in post("network/profiles")
    assert "1 sesi" in post("network/disconnect", id=1)
    assert [v for k,v in calls if k=="/ppp/active/remove"] == [["=.id=*test-user"]]
    assert "ONU-42" in post("network/genie", id=1)
    xml = b'<Inform xmlns="urn:dslforum-org:cwmp-1-2"><SerialNumber>SN-42</SerialNumber><Manufacturer>Uji</Manufacturer></Inform>'
    assert "InformResponse" in http("/acs", xml, {"Authorization":basic("acs","test-device-password")})
    assert "SN-42" in http("/admin/network", headers=admin)
    request = str(uuid.uuid4())
    for _ in range(2):
        post("provision", request=request, id=1, serial="SN-42", pon="1/1", profile="Fiber")
    assert sum(k=="/provision" for k,v in calls)==1
    message = json.dumps(dict(message_id="fixture",from_number="6281000",message="cek tagihan")).replace("from_number","from").encode()
    for _ in range(2):
        http("/api/webhook/mpwa", message, {"Content-Type":"application/json","x-webhook-secret":"a"*32})
    assert sum(k=="/api/send-message" for k,v in calls)==1
    post("action/generate", id=1, period="2098-01")
    assert "<svg" in post("qr/1")
    for _ in range(2):
        http("/api/webhook/qris", json.dumps(dict(invoice=1,amount=100001,reference="local-only")).encode(),
             {"Content-Type":"application/json","x-webhook-secret":"b"*32})
    assert "Lunas" in http("/admin/invoice/1",headers=admin)
    with sqlite3.connect("test.db") as c:
        assert c.execute("SELECT active_until FROM subscribers").fetchone()==("2098-02-15",)
        assert c.execute("SELECT count(*) FROM receipts").fetchone()==(1,)
    print("METRIC QRIS nominal, replay and expiry OK")
    print("METRIC RADIUS signed PAP, RouterOS, ACS, GenieACS, OLT gateway, MPWA OK")


with tempfile.TemporaryDirectory() as directory:
    os.chdir(directory)
    with open("snmpbulkwalk","w") as mock:
        mock.write('#!/bin/bash\n[[ "$7" = "127.0.0.1" ]] || exit 1\necho "${8}.1.42 = STRING: SN-TEST"\n')
    os.chmod("snmpbulkwalk",0o700)
    os.environ.update(OLT_ADDR="127.0.0.1",PATH=directory+":"+os.environ["PATH"])
    with open("users.json","w") as users:
        json.dump({"test-user":"fixture"},users)
    endpoint = "http://127.0.0.1:8990"
    payload="00020101021153033605802ID6304"
    os.environ.update(QRIS_PAYLOAD=payload+format(binascii.crc_hqx(payload.encode(),65535),"04X"),QRIS_SECRET="b"*32)
    os.environ.update(BILLING_PASSWORD=uuid.uuid4().hex,BILLING_DB="test.db",RADIUS_BIND="127.0.0.1",
        ISOLIR_LISTEN="127.0.0.1:3002",RADIUS_NAS="127.0.0.1",RADIUS_SECRET=secret.decode(),RADIUS_USERS_FILE="users.json",ISOLIR_POOL="pool-isolir",
        ROS_ADDR="127.0.0.1:8991",ROS_USER="local",ROS_PASSWORD="fixture",ACS_USER="acs",ACS_PASSWORD="test-device-password",
        MPWA_KEY="fixture",MPWA_SECRET="a"*32,MPWA_SENDER="6282000",MPWA_URL=endpoint,OLT_GATEWAY=endpoint,OLT_TOKEN="fixture",GENIEACS_URL=endpoint)
    services = [http_server.HTTPServer(("127.0.0.1",8990),Gateway),socketserver.TCPServer(("127.0.0.1",8991),Router)]
    for server in services:
        threading.Thread(target=server.serve_forever,daemon=True).start()
    process = subprocess.Popen([sys.argv[1]])
    try:
        for _ in range(100):
            try:
                if http("/health")=="ok":
                    break
            except OSError:
                time.sleep(0.1)
        exercise()
    finally:
        process.terminate()
        process.wait(5)
