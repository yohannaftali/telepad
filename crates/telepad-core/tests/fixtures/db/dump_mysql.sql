-- Telepad dump of `shop`
-- Server: 10.11.6-MariaDB
-- Restore with Run SQL file, the mysql client or psql.

/*!40101 SET NAMES utf8mb4 */;
/*!40014 SET @OLD_FOREIGN_KEY_CHECKS=@@FOREIGN_KEY_CHECKS, FOREIGN_KEY_CHECKS=0 */;
/*!40014 SET @OLD_UNIQUE_CHECKS=@@UNIQUE_CHECKS, UNIQUE_CHECKS=0 */;
/*!40101 SET @OLD_SQL_MODE=@@SQL_MODE, SQL_MODE='NO_AUTO_VALUE_ON_ZERO' */;
/*!40103 SET @OLD_TIME_ZONE=@@TIME_ZONE, TIME_ZONE='+00:00' */;

CREATE DATABASE IF NOT EXISTS `shop` /*!40100 DEFAULT CHARACTER SET utf8mb4 */;
USE `shop`;

--
-- Table `items`
--
DROP TABLE IF EXISTS `items`;
CREATE TABLE `items` (
  `id` int(11) NOT NULL AUTO_INCREMENT,
  `name` varchar(50) NOT NULL,
  `photo` blob DEFAULT NULL,
  PRIMARY KEY (`id`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4;

-- Data of `items`
INSERT INTO `items` (`id`, `name`, `photo`) VALUES
(1, 'Widget; large', NULL),
(2, 'O\'Brien\nline', 0x8950);
INSERT INTO `items` (`id`, `name`, `photo`) VALUES
(3, 'DELIMITER //', NULL);

-- View `v_items`
DROP VIEW IF EXISTS `v_items`;
CREATE ALGORITHM=UNDEFINED SQL SECURITY DEFINER VIEW `v_items` AS select `items`.`id` AS `id` from `items`;

-- procedure `touch_item`
DROP PROCEDURE IF EXISTS `touch_item`;
SET SESSION sql_mode = 'STRICT_TRANS_TABLES';
DELIMITER ;;
CREATE PROCEDURE `touch_item`(IN p_id INT)
BEGIN
  UPDATE items SET name = name WHERE id = p_id;
END;;
DELIMITER ;

-- trigger `items_bi`
DROP TRIGGER IF EXISTS `items_bi`;
SET SESSION sql_mode = '';
DELIMITER ;;
CREATE TRIGGER items_bi BEFORE INSERT ON items FOR EACH ROW BEGIN SET NEW.name = TRIM(NEW.name); END;;
DELIMITER ;

/*!40103 SET TIME_ZONE=@OLD_TIME_ZONE */;
/*!40101 SET SQL_MODE=@OLD_SQL_MODE */;
/*!40014 SET FOREIGN_KEY_CHECKS=@OLD_FOREIGN_KEY_CHECKS */;
/*!40014 SET UNIQUE_CHECKS=@OLD_UNIQUE_CHECKS */;

-- Dump completed
