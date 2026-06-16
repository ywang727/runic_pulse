#!/usr/bin/env python3
"""
mqtt_ack_server.py
==================
Subscribes to runic_pulse/telemetry, pretty-prints received telemetry,
and publishes "ack" back to runic_pulse/ack/<imei> so the device's
ACK_SIGNAL fires and it can dequeue the payload successfully.

Requirements:
    pip install paho-mqtt

Usage:
    python scripts/mqtt_ack_server.py
"""

import json
import time
import paho.mqtt.client as mqtt

# ── Configuration ─────────────────────────────────────────────────────────────
BROKER_HOST = "broker.emqx.io"
BROKER_PORT = 1883
TELEMETRY_TOPIC = "runic_pulse/telemetry"
ACK_TOPIC_PREFIX = "runic_pulse/ack"
CLIENT_ID = "runic_pulse_ack_server"
KEEPALIVE = 60
# ──────────────────────────────────────────────────────────────────────────────


def on_connect(client, userdata, flags, reason_code, properties):
    if reason_code == 0:
        print(f"Connected to {BROKER_HOST}:{BROKER_PORT}")
        client.subscribe(TELEMETRY_TOPIC, qos=0)
        print(f"Subscribed to '{TELEMETRY_TOPIC}'")
        print(" Waiting for device messages...\n")
    else:
        print(f"Connection failed, reason_code={reason_code}")


def on_message(client, userdata, msg):
    ts = time.strftime("%Y-%m-%d %H:%M:%S")
    raw = msg.payload.decode("utf-8", errors="replace")

    print(f"[{ts}] ← Received on '{msg.topic}'")
    print(f"     Raw: {raw}")

    # ── Parse JSON telemetry ──────────────────────────────────────────────────
    try:
        data = json.loads(raw)
    except json.JSONDecodeError as e:
        print(f"     [!] JSON parse error: {e} — ACK NOT sent\n")
        return

    imei = data.get("imei", "").strip()
    if not imei:
        print("     [!] No 'imei' field in payload — ACK NOT sent\n")
        return

    # ── Pretty-print telemetry ────────────────────────────────────────────────
    print(f"     IMEI      : {imei}")
    print(f"     Timestamp : {data.get('ts', 'N/A')}")
    print(f"     Voltage   : {data.get('v', 'N/A')} V")
    print(f"     Temp      : {data.get('t', 'N/A')} °C")
    print(f"     Humidity  : {data.get('h', 'N/A')} %")
    print(f"     Pressure  : {data.get('p', 'N/A')} Pa")
    print(f"     Lux       : {data.get('l', 'N/A')}")
    print(f"     GPS       : lat={data.get('lat', 'N/A')} lon={data.get('lon', 'N/A')} "
          f"alt={data.get('alt', 'N/A')}m spd={data.get('spd', 'N/A')} m/s")

    # ── Publish ACK ───────────────────────────────────────────────────────────
    ack_topic = f"{ACK_TOPIC_PREFIX}/{imei}"
    result = client.publish(ack_topic, payload="ack", qos=0)
    if result.rc == mqtt.MQTT_ERR_SUCCESS:
        print(f"ACK published → '{ack_topic}'\n")
    else:
        print(f"ACK publish failed (rc={result.rc})\n")


def on_disconnect(client, userdata, flags, reason_code, properties):
    if reason_code != 0:
        print(f"Unexpected disconnect (reason_code={reason_code}). Reconnecting...")


def main():
    print("=" * 60)
    print("  Runic Pulse MQTT ACK Server")
    print(f"  Broker : {BROKER_HOST}:{BROKER_PORT}")
    print(f"  Listen : {TELEMETRY_TOPIC}")
    print(f"  ACK to : {ACK_TOPIC_PREFIX}/<imei>")
    print("=" * 60)
    print()

    client = mqtt.Client(
        mqtt.CallbackAPIVersion.VERSION2,
        client_id=CLIENT_ID,
        clean_session=True,
    )
    client.on_connect = on_connect
    client.on_message = on_message
    client.on_disconnect = on_disconnect

    client.connect(BROKER_HOST, BROKER_PORT, keepalive=KEEPALIVE)

    try:
        client.loop_forever()
    except KeyboardInterrupt:
        print("\nShutting down ACK server.")
        client.disconnect()


if __name__ == "__main__":
    main()
