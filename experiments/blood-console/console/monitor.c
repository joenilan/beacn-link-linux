// stdin is a private Unix datagram socket only in the opt-in Rust companion.
// Do not touch the terminal or session bus when running the standalone demo.
#include <errno.h>
#include <fcntl.h>
#include <sys/stat.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>
#include <sys/socket.h>
#include <unistd.h>

static int local_datagram(int fd) {
    int kind = 0, domain = 0;
    socklen_t size = sizeof(int);
    return !getsockopt(fd, SOL_SOCKET, SO_TYPE, &kind, &size) && kind == SOCK_DGRAM &&
           !getsockopt(fd, SOL_SOCKET, SO_DOMAIN, &domain, &size) && domain == AF_UNIX;
}

int32_t linx_monitor_mode(void) {
    const char *reader = getenv("LINX_MONITOR_READER");
    const char *trial = getenv("LINX_MAP_TRIAL");
    const char *control = getenv("LINX_MAP_CONTROL");
    if (!reader && !trial && !control) return 0;
    if ((!!reader + !!trial + !!control) != 1 || !local_datagram(STDIN_FILENO)) return -1;
    if (reader) return !strcmp(reader, "1") ? 1 : -1;
    if (!local_datagram(STDOUT_FILENO)) return -1;
    if (control) return !strcmp(control, "1") ? 3 : -1;
    return !strcmp(trial, "1") ? 2 : -1;
}

// Opened for the Sound map alone. The console stays unmapped until asked for.
int32_t linx_monitor_start_hidden(void) {
    const char *hidden = getenv("LINX_START_HIDDEN");
    return linx_monitor_mode() == 3 && hidden && !strcmp(hidden, "1");
}

// Surface reports are separate from audio commands. The primary never
// places a token on this channel. The last byte echoes the display toggle.
int32_t linx_monitor_window_event(int32_t kind, int32_t parity) {
    if (linx_monitor_mode() != 3 || kind < 0 || kind > 4 || parity < 0 || parity > 1) return -1;
    const uint8_t packet[] = { 'L', 'X', 'K', '2', (uint8_t)kind, (uint8_t)parity };
    ssize_t n = send(STDOUT_FILENO, packet, sizeof(packet), MSG_DONTWAIT | MSG_NOSIGNAL);
    if (n < 0 && (errno == EAGAIN || errno == EWOULDBLOCK || errno == EINTR)) return 0;
    return n == (ssize_t)sizeof(packet) ? 1 : -1;
}

// Each controller has a private protocol. The Rust owner independently
// validates every command. The normal reader has no request path.
// Never write to the display feed, the desktop console or an ordinary pipe.
int32_t linx_monitor_request(const uint8_t *data, uint64_t len) {
    const int mode = linx_monitor_mode();
    if (len != 44 || (mode != 2 && mode != 3) ||
        memcmp(data, mode == 3 ? "LXC1" : "LXM1", 4)) return -1;
    return send(STDOUT_FILENO, data, len, MSG_DONTWAIT | MSG_NOSIGNAL) == 44 ? 1 : -1;
}

int32_t linx_monitor_reply(uint8_t *data, uint64_t len) {
    const int mode = linx_monitor_mode();
    if (len != 32 || (mode != 2 && mode != 3)) return -1;
    ssize_t n = recv(STDOUT_FILENO, data, len, MSG_DONTWAIT | MSG_TRUNC);
    if (n < 0 && (errno == EAGAIN || errno == EWOULDBLOCK || errno == EINTR)) return 0;
    return n == 32 && !memcmp(data, mode == 3 ? "LXA1" : "LXR1", 4) ? 1 : -1;
}

// Each frame is independent. Coalesce queued readings after a slow frame.
int32_t linx_monitor_receive(uint8_t *out, uint64_t capacity) {
    int32_t last = 0;
    for (int i = 0; i < 64; ++i) {
        ssize_t n = recv(STDIN_FILENO, out, capacity, MSG_DONTWAIT | MSG_TRUNC);
        if (n < 0 && (errno == EAGAIN || errno == EWOULDBLOCK || errno == EINTR)) break;
        if (n <= 0 || (uint64_t)n > capacity || (n == 4 && !memcmp(out, "LXBY", 4))) return -1;
        last = (int32_t)n;
    }
    return last;
}

// A private descriptor must not alias the display, control or another peer.
static int32_t desktop_socket(const char *name, int other_fd, int settings) {
    const char *value = getenv(name);
    const int mode = linx_monitor_mode();
    if (!value || (mode != 3 && !(settings && mode == 1))) return -1;
    if (!*value || strspn(value, "0123456789") != strlen(value)) return -2;
    long number = strtol(value, NULL, 10);
    if (number < 3 || number > INT32_MAX) return -2;
    int fd = (int)number;
    struct stat data, other;
    if (!local_datagram(fd) || fstat(fd, &data)) return -2;
    for (int i = 0; i <= 1; ++i) {
        if (fstat(i, &other) || (data.st_dev == other.st_dev && data.st_ino == other.st_ino)) return -2;
    }
    if (other_fd >= 3 && (fstat(other_fd, &other) ||
        (data.st_dev == other.st_dev && data.st_ino == other.st_ino))) return -2;
    if (fcntl(fd, F_SETFD, FD_CLOEXEC)) return -2;
    return fd;
}

int32_t linx_monitor_activation_open(void) {
    return desktop_socket("LINX_ACTIVATION_FD", -1, 0);
}

int32_t linx_monitor_appearance_open(int32_t activation) {
    if (activation < 3) return -1;
    return desktop_socket("LINX_APPEARANCE_FD", activation, 0);
}

int32_t linx_monitor_settings_open(int32_t activation, int32_t appearance) {
    if (linx_monitor_mode() == 3 && (activation < 3 || appearance < 3)) return -1;
    int fd = desktop_socket("LINX_SETTINGS_FD", activation, 1);
    struct stat data, other;
    if (fd >= 3 && appearance >= 3 && (fstat(fd, &data) || fstat(appearance, &other) ||
        (data.st_dev == other.st_dev && data.st_ino == other.st_ino))) return -2;
    return fd;
}

int32_t linx_monitor_settings_send(int32_t fd, const uint8_t *data, uint64_t len) {
    if (fd < 3 || linx_monitor_mode() != 3 || len != 16 || memcmp(data, "LXS1", 4)) return -1;
    return send(fd, data, len, MSG_DONTWAIT | MSG_NOSIGNAL) == 16 ? 1 : -1;
}

int32_t linx_monitor_settings_receive(int32_t fd, uint8_t *data, uint64_t len) {
    if (fd < 3 || len != 16) return -1;
    ssize_t n = recv(fd, data, len, MSG_DONTWAIT | MSG_TRUNC);
    if (n < 0 && (errno == EAGAIN || errno == EWOULDBLOCK || errno == EINTR)) return 0;
    return n == 16 && !memcmp(data, "LXS1", 4) ? 1 : -1;
}

int32_t linx_monitor_appearance_send(int32_t fd, const uint8_t *data, uint64_t len) {
    if (fd < 3 || len != 16 || memcmp(data, "LXP1", 4)) return -1;
    ssize_t n = send(fd, data, len, MSG_DONTWAIT | MSG_NOSIGNAL);
    if (n < 0 && (errno == EAGAIN || errno == EWOULDBLOCK || errno == EINTR)) return 0;
    return n == 16 ? 1 : -1;
}

int32_t linx_monitor_appearance_receive(int32_t fd, uint8_t *data, uint64_t len) {
    if (fd < 3 || len != 16) return -1;
    ssize_t n = recv(fd, data, len, MSG_DONTWAIT | MSG_TRUNC);
    if (n < 0 && (errno == EAGAIN || errno == EWOULDBLOCK || errno == EINTR)) return 0;
    return n == 16 && !memcmp(data, "LXP1", 4) ? 1 : -1;
}

int32_t linx_monitor_desktop_close(int32_t fd) {
    return fd >= 3 ? close(fd) : 0;
}

int32_t linx_monitor_activation_signal(int32_t fd, const uint8_t *data, uint64_t len) {
    if (fd < 3 || len != 16 || memcmp(data, "LXF1", 4)) return -1;
    return send(fd, data, len, MSG_DONTWAIT | MSG_NOSIGNAL) == 16 ? 1 : -1;
}

int32_t linx_monitor_activation_receive(int32_t fd, uint8_t *out, uint64_t len) {
    if (fd < 3 || len != 16 + 4095) return -1;
    ssize_t n = recv(fd, out, len, MSG_DONTWAIT | MSG_TRUNC);
    if (n < 0 && (errno == EAGAIN || errno == EWOULDBLOCK || errno == EINTR)) return 0;
    return n >= 16 && (uint64_t)n <= len ? (int32_t)n : -1;
}
