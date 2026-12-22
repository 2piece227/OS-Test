/*
 * Stands in for xkbcomp. The X server compiles the same two keymaps at every
 * start; board/post-build-desktop.sh compiled them already:
 *   /usr/share/rvweb/xkb/N.xkb  input,  N.xkm  result
 * If the input is one of those, the result is copied. Anything else goes to
 * the real program.
 */
#include <fcntl.h>
#include <stdio.h>
#include <string.h>
#include <sys/wait.h>
#include <unistd.h>

#define DIR "/usr/share/rvweb/xkb/"
#define REAL "/usr/bin/xkbcomp.real"

static ssize_t slurp(int fd, char *b, size_t max)
{
	size_t n = 0;
	ssize_t r;
	while (n < max && (r = read(fd, b + n, max - n)) > 0)
		n += r;
	return n;
}

static int spit(int fd, const char *b, size_t n)
{
	while (n) {
		ssize_t r = write(fd, b, n);
		if (r <= 0)
			return -1;
		b += r;
		n -= r;
	}
	return 0;
}

int main(int argc, char **argv)
{
	static char in[65536], known[4096], out[65536];
	int from_stdin = 0;
	for (int i = 1; i < argc; i++)
		from_stdin |= !strcmp(argv[i], "-");
	if (!from_stdin) {
		execv(REAL, argv);
		perror(REAL);
		return 1;
	}
	size_t n = slurp(0, in, sizeof in);
	for (int i = 0; i < 8; i++) {
		char path[64];
		snprintf(path, sizeof path, DIR "%d.xkb", i);
		int fd = open(path, O_RDONLY);
		if (fd < 0)
			break;
		size_t k = slurp(fd, known, sizeof known);
		close(fd);
		if (k != n || memcmp(in, known, n))
			continue;
		snprintf(path, sizeof path, DIR "%d.xkm", i);
		if ((fd = open(path, O_RDONLY)) < 0)
			break;
		k = slurp(fd, out, sizeof out);
		close(fd);
		if (k == 0 || k == sizeof out)
			break;
		unlink(argv[argc - 1]);
		if ((fd = open(argv[argc - 1], O_WRONLY | O_CREAT | O_EXCL, 0644)) < 0)
			break;
		if (spit(fd, out, k) == 0 && close(fd) == 0)
			return 0;
		break;
	}
	/* pass on what was read so far, then the rest */
	int p[2], st = 1;
	if (pipe(p))
		return 1;
	pid_t pid = fork();
	if (pid == 0) {
		dup2(p[0], 0);
		close(p[0]);
		close(p[1]);
		execv(REAL, argv);
		_exit(127);
	}
	close(p[0]);
	do
		if (spit(p[1], in, n))
			break;
	while ((n = slurp(0, in, sizeof in)) > 0);
	close(p[1]);
	waitpid(pid, &st, 0);
	return WIFEXITED(st) ? WEXITSTATUS(st) : 1;
}
