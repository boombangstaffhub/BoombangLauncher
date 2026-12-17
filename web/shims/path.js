const join = (...parts) => parts.filter(p => p !== undefined && p !== null && String(p) !== '').join('/').replace(/\\/g, '/').replace(/\/+/g, '/');
module.exports = { join, resolve: join, dirname: p => String(p).replace(/\\/g, '/').split('/').slice(0, -1).join('/'), basename: p => String(p).replace(/\\/g, '/').split('/').pop(), sep: '/' };
