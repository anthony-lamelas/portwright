"""Gates: pass/fail checks run by plain code. Agents can't decide their own result."""

from __future__ import annotations

from concurrent.futures import ThreadPoolExecutor
from contextlib import contextmanager
from dataclasses import asdict, dataclass, field


@dataclass
class GateResult:
    """The outcome of one gate. ``summary`` is short enough to show an agent."""

    name: str
    passed: bool
    summary: str
    details: dict = field(default_factory=dict)

    def to_dict(self) -> dict:
        return asdict(self)


@contextmanager
def stoppable_pool(workers: int):
    """A thread pool whose queued work is dropped when the run is stopped.

    A plain ``with ThreadPoolExecutor()`` waits for every queued item on the way out,
    even when SIGTERM is what is unwinding the block. Markdown's run kept planting
    mutants for an hour after it was told to stop (#119). Here a stop cancels what
    hasn't started; only the items already running finish.
    """
    pool = ThreadPoolExecutor(max_workers=max(1, workers))
    try:
        yield pool
    except BaseException:
        pool.shutdown(wait=False, cancel_futures=True)
        raise
    pool.shutdown(wait=True)
