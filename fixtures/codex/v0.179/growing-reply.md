Here is how the build works, step by step. It starts with the configuration and ends with a signed file.

## Before you start

You need **three things** on the computer: a compiler, a `config.toml` file and about 2 GB of free space. The file is read once, when the program starts, so a change needs a restart.

1. **Compiler:** any version from this year works, and the newest one is the safest choice for everybody.
2. **Settings:** copy `example.toml` to `config.toml`.
3. **Space:** old builds can be deleted.

- A first point that is long enough to be wrapped over more than one line in a normal terminal window.
  - A nested point with *emphasis* in it.
- A second point with a [link](https://example.com/docs/build) in it.

```python
def build(name, clean=False):
    if clean:
        remove("target")

    return run(["make", name])  # returns the exit code
```

The same thing without a language:

```
make all
make sign
```

| Step | Time |
|:--|--:|
| Compile | 90 s |
| Sign | 2 s |

> A quoted remark about signing: never share the key.

Text with 2 * 3 * 4 = 24, snake_case_names, <angle brackets> and wide text: 日本語のテキスト. It goes on for a little while, so that this paragraph is wrapped as well.

### What can go wrong

If the disk is full the build stops with an error. Delete the `target` folder and start again. If signing fails, check that the key is there. The program never retries by itself, because a second try with a wrong key locks it.

That is all. The finished file is in `dist`.
