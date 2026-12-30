"""rec.py OUT : what the default loudspeaker plays (WASAPI loopback), as 16-bit samples in OUT.raw, with the wall clock of each piece in OUT.csv. Ends when OUT.stop exists."""
import os, sys, time
import pyaudiowpatch as pa
out = sys.argv[1]; p = pa.PyAudio(); d = p.get_default_wasapi_loopback(); r = int(d['defaultSampleRate']); c = d['maxInputChannels']
print('records', d['name'], r, 'Hz', c, 'channels', flush=True); open(out + '.fmt', 'w').write('%d %d' % (r, c))
raw = open(out + '.raw', 'wb'); t = open(out + '.csv', 'w'); n = [0]
def take(data, frames, info, status): raw.write(data); n[0] += frames; t.write('%.3f,%d\n' % (time.time(), n[0])); return None, pa.paContinue
k = p.open(format=pa.paInt16, channels=c, rate=r, input=True, input_device_index=d['index'], frames_per_buffer=r // 50, stream_callback=take)
while not os.path.exists(out + '.stop'): time.sleep(.1)
raw.flush(); t.flush(); print('frames', n[0], flush=True); os._exit(0)
