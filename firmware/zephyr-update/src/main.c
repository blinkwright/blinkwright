/* Talks on the same serial port that MCUmgr uses, as many programs do. */
#include <zephyr/dfu/mcuboot.h>
#include <zephyr/kernel.h>
#include <zephyr/storage/flash_map.h>
#include <zephyr/sys/printk.h>

int main(void)
{
	struct mcuboot_img_header header;
	int seconds = 0;

	if (boot_read_bank_header(PARTITION_ID(slot0_partition), &header, sizeof(header)) == 0) {
		printk("version %u.%u.%u\n", header.h.v1.sem_ver.major,
		       header.h.v1.sem_ver.minor, header.h.v1.sem_ver.revision);
	}
	while (true) {
		printk("running for %d s\n", seconds++);
		k_sleep(K_SECONDS(1));
	}
	return 0;
}
