################################################################################
#
# rvweb-apps
#
################################################################################

RVWEB_APPS_VERSION = 1
RVWEB_APPS_SITE = $(BR2_EXTERNAL_RVWEB_PATH)/package/rvweb-apps/src
RVWEB_APPS_SITE_METHOD = local
RVWEB_APPS_DEPENDENCIES = fltk

define RVWEB_APPS_BUILD_CMDS
	$(TARGET_CXX) $(TARGET_CXXFLAGS) -std=c++17 -Wall -o $(@D)/rvweb-apps \
		$(@D)/main.cpp $(@D)/desk.cpp $(@D)/files.cpp $(@D)/edit.cpp \
		$(TARGET_LDFLAGS) -lfltk -lX11
endef

define RVWEB_APPS_INSTALL_TARGET_CMDS
	$(INSTALL) -D -m 0755 $(@D)/rvweb-apps $(TARGET_DIR)/usr/bin/rvweb-apps
	ln -sf rvweb-apps $(TARGET_DIR)/usr/bin/rvdesk
	ln -sf rvweb-apps $(TARGET_DIR)/usr/bin/rvfiles
	ln -sf rvweb-apps $(TARGET_DIR)/usr/bin/rvedit
endef

$(eval $(generic-package))
