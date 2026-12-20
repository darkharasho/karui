// Node-API addons are not supported yet; loading one fails with ERR_DLOPEN_FAILED (in Node the
// fixture is not a valid shared library, so it fails with the same code).
for (const spec of ['./fixtures/addon/fake.node', './fixtures/addon/fake']) {
  try {
    require(spec);
  } catch (err) {
    console.log(err.code);
  }
}
