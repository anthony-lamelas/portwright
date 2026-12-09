"""#240: a paused run waited out every queued item of a gate's thread pool."""

import threading
import time

import pytest

from portwright import resources


def test_a_stopping_run_drops_the_gate_pools_queue():
    started = []
    release = threading.Event()

    def item(n):
        started.append(n)
        release.wait(5)
        return n

    begun = time.monotonic()
    with pytest.raises(SystemExit):
        with resources.gate_pool(2) as pool:
            results = pool.map(item, range(50))
            while len(started) < 2:
                time.sleep(0.01)
            release.set()  # the two running items finish; the 48 queued ones never start
            raise SystemExit(143)  # what cli's SIGTERM handler raises in the main thread
    assert len(started) <= 4, started
    assert time.monotonic() - begun < 5
    del results


def test_the_gate_pool_still_waits_for_its_work_normally():
    with resources.gate_pool(3) as pool:
        futures = [pool.submit(lambda n=n: (time.sleep(0.01), n)[1]) for n in range(10)]
    assert all(future.done() for future in futures)
    assert [future.result() for future in futures] == list(range(10))
