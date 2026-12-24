# Payment retry policy

Failed card charges are retried three times: after one minute, after ten minutes and after two hours. A decline with the code `DO_NOT_HONOR` is never retried, because the bank will not change its mind.

The delay lives in `charge_backoff` in `billing/config.toml`. Raising the number of attempts above three needs a word with Tess first, since the processor charges us per attempt.
