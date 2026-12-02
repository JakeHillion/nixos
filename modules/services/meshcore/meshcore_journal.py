import argparse
import asyncio
import json
import re
import sys
import time

from meshcore import EventType, MeshCore
from systemd import journal


def log(message, **fields):
    journal.send(
        message,
        **{
            f"MESHCORE_{k.upper()}": v
            for k, v in fields.items()
            if v is not None
        },
    )


def contact_name(mc, prefix):
    contact = mc.get_contact_by_key_prefix(prefix)
    return contact["adv_name"] if contact else None


async def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--port", required=True)
    parser.add_argument("--telemetry-target-file", required=True)
    parser.add_argument("--telemetry-interval", type=int, required=True)
    args = parser.parse_args()

    with open(args.telemetry_target_file) as f:
        target = f.read().strip()

    mc = await MeshCore.create_serial(args.port)
    disconnected = asyncio.Event()

    async def on_disconnect(event):
        disconnected.set()

    async def on_contact_msg(event):
        p = event.payload
        sender = contact_name(mc, p["pubkey_prefix"]) or p["pubkey_prefix"]
        log(
            f"{sender}: {p['text']}",
            event="message",
            kind="direct",
            sender=p["pubkey_prefix"],
            sender_name=contact_name(mc, p["pubkey_prefix"]),
            text=p["text"],
            snr=p.get("SNR"),
            path_len=p["path_len"],
            sender_timestamp=p["sender_timestamp"],
        )

    async def on_channel_msg(event):
        p = event.payload
        log(
            f"channel {p['channel_idx']}: {p['text']}",
            event="message",
            kind="channel",
            channel=p["channel_idx"],
            text=p["text"],
            snr=p.get("SNR"),
            path_len=p["path_len"],
            sender_timestamp=p["sender_timestamp"],
        )

    async def on_advert(event):
        key = event.payload["public_key"]
        name = contact_name(mc, key[:12])
        log(
            f"advert from {name or key}",
            event="advert",
            public_key=key,
            name=name,
        )

    async def on_new_contact(event):
        p = event.payload
        log(
            f"advert from new node {p.get('adv_name') or p['public_key']}",
            event="advert",
            public_key=p["public_key"],
            name=p.get("adv_name"),
            latitude=p.get("adv_lat"),
            longitude=p.get("adv_lon"),
        )

    mc.subscribe(EventType.DISCONNECTED, on_disconnect)
    mc.subscribe(EventType.CONTACT_MSG_RECV, on_contact_msg)
    mc.subscribe(EventType.CHANNEL_MSG_RECV, on_channel_msg)
    mc.subscribe(EventType.ADVERTISEMENT, on_advert)
    mc.subscribe(EventType.NEW_CONTACT, on_new_contact)

    await mc.commands.set_time(int(time.time()))
    await mc.ensure_contacts()
    await mc.start_auto_message_fetching()

    # Messages queued before we connected don't raise a waiting event
    while (await mc.commands.get_msg()).type not in (
        EventType.NO_MORE_MSGS,
        EventType.ERROR,
    ):
        pass

    async def poll_telemetry():
        while True:
            lpp = await mc.commands.req_telemetry_sync(target)
            if lpp is None:
                log("no telemetry reply", event="telemetry", target=target)
            else:
                fields = {}
                for entry in lpp:
                    name = re.sub(
                        r"\W", "_", f"{entry['type']}_{entry['channel']}"
                    )
                    value = entry["value"]
                    if isinstance(value, dict):
                        for k, v in value.items():
                            fields[f"{name}_{k}"] = v
                    else:
                        fields[name] = value
                log(
                    f"telemetry: {json.dumps(lpp)}",
                    event="telemetry",
                    target=target,
                    **fields,
                )
            await asyncio.sleep(args.telemetry_interval)

    poller = asyncio.create_task(poll_telemetry())
    await disconnected.wait()
    poller.cancel()
    sys.exit("lost the serial connection")


asyncio.run(main())
