/* drv.pnk's FFI shim, which talks to Microkit. */
void ffinotify(unsigned char *c, long clen, unsigned char *a, long alen) {
    microkit_notify(3);
}
