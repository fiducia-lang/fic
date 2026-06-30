#ifndef PINGPONG_H
#define PINGPONG_H

/* Console logging for the ping-pong demo. Implemented in pingpong.c, which is
 * compiled and linked alongside each generated PD unit (separate-driver
 * import: the generated `.c` only #includes this header). */
void say_ping(void);
void say_pong(void);

#endif /* PINGPONG_H */
