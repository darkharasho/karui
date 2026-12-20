const a = require('./cycle-a');
exports.sawA = Object.keys(a).join();
