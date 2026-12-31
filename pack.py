"""Hängt das Programm komprimiert an den Installer an."""
import struct, sys, zlib
stub, app, out = sys.argv[1:4]
a = open(app, 'rb').read()
c = zlib.compressobj(9, zlib.DEFLATED, -15)
d = c.compress(a) + c.flush()
open(out, 'wb').write(open(stub, 'rb').read() + d + struct.pack('<QQ', len(d), len(a)) + b'SRSPACK1')
